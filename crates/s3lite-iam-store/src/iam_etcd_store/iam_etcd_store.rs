use crate::*;
use crate::prelude::*;
use crate::domain::kernel::pathx;
use s3lite_etcd::{EtcdClient, KeyValue};
use std::any::Any;
use crate::internal::{config, kms};
use s3lite_ctx::Ctx;
use crate::iam_etcd_store::etcd_kvs::extract_path_prefix_and_suffix;
use crate::iam_etcd_store::user_ref::UserRef;
use crate::iam_etcd_store::user_key_space::UserKeySpace;
use crate::removed_records::{is_removal, removals_are_real, shared_form};
use s3lite_types::reloc::iam::{shared_policy_form, whole_built_in};

// IAMEtcdStore implements IAMStorageAPI
pub struct IAMEtcdStore {
    // Protect access to storage within the current server.
    // sync.RWMutex (embedded) + *iamCache (embedded): the lock owns the cache.
    pub iam_cache: Arc<parking_lot::RwLock<IamCache>>,
    pub index: Arc<IamRevisionIndex>,

    pub users_sys_type: UsersSysType,

    pub client: Arc<EtcdClient>,

    pub auth: AuthCtx<'static>,
}

// The watch of the IAM config is the one store capability beyond IAMStorageAPI (see `IAMStorageAPI::as_watcher`).
impl IamConfigWatcher for IAMEtcdStore {
    fn watch(self: Arc<Self>, ctx: &Ctx, key_path: &str) -> tokio::sync::mpsc::Receiver<IamWatchEvent> {
        IAMEtcdStore::watch(&self, ctx, key_path)
    }
}

// NOTE(port): impl IAMStorageAPI for IAMEtcdStore delegating to the inherent methods above.
#[async_trait::async_trait]
impl IAMStorageAPI for IAMEtcdStore {
    fn as_any(&self) -> &dyn Any { self }
    fn as_watcher(self: Arc<Self>) -> Option<Arc<dyn IamConfigWatcher>> { Some(self) }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { IAMEtcdStore::get_users_sys_type(self) }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { IAMEtcdStore::load_policy_doc(self, ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { IAMEtcdStore::load_policy_doc_with_retry(self, ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { IAMEtcdStore::load_policy_docs(self, ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { IAMEtcdStore::load_user(self, ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { IAMEtcdStore::load_secret_key(self, ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { IAMEtcdStore::load_users(self, ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> { IAMEtcdStore::load_group(self, ctx, group, map).await }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { IAMEtcdStore::load_groups(self, ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { IAMEtcdStore::load_mapped_policy(self, ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { IAMEtcdStore::load_mapped_policy_with_retry(self, ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { IAMEtcdStore::load_mapped_policies(self, ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), path: &str, opts: Vec<Options>) -> Result<()> { IAMEtcdStore::save_iam_config(self, ctx, item, path, opts).await }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> { IAMEtcdStore::load_iam_config(self, ctx, item, path).await }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { IAMEtcdStore::delete_iam_config(self, ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { IAMEtcdStore::revision_index(self) }
}

impl IAMEtcdStore {
    pub fn revision_index(&self) -> Arc<IamRevisionIndex> { self.index.clone() }

    pub fn get_users_sys_type(&self) -> UsersSysType {
        self.users_sys_type.clone()
    }

    pub async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), item_path: &str, opts: Vec<Options>) -> Result<()> {
        let mut data = marshal_iam_any(item)?;
        if removals_are_real(&self.auth.host.node.sys_dirs()) {
            data = shared_form(item, data)?;
            data = shared_policy_form(item_path, item, data)?;
        }
        let plain = data.clone();
        let gkms = self.auth.kms();
        if let Some(gkms) = gkms {
            data = config::encrypt_bytes(&gkms, &data, &kms::Context::from([
                (self.auth.host.node.sys_dirs().meta().to_string(), pathx::join(&[self.auth.host.node.sys_dirs().meta(), item_path])),
            ])).await?;
        }
        match self.kept_removal(item_path).filter(|_| is_removal(item)) {
            // the record goes before its removal is noted: nothing is hidden here while the original can still use it
            Some(removed) => {
                delete_key_etcd(ctx, &self.client, item_path).await?;
                save_key_etcd(ctx, &self.client, &removed, &data, &opts).await?;
            }
            None => save_key_etcd(ctx, &self.client, item_path, &data, &opts).await?,
        }
        self.index.observe(item_path, &plain);
        Ok(())
    }

    pub async fn decode_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), data: &[u8], path: &str) -> Result<()> {
        let data = decrypt_data_with(&self.auth, ctx, data, path).await?;
        self.index.observe(path, &data);
        unmarshal_iam_any(&data, item)
    }

    pub async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> {
        let data = self.load_iam_config_bytes(ctx, path).await?;
        unmarshal_iam_any(&data, item)
    }

    pub async fn load_iam_config_bytes(&self, ctx: &Ctx, path: &str) -> Result<Vec<u8>> {
        let data = self.read_record(ctx, path).await?;
        let data = decrypt_data_with(&self.auth, ctx, &data, path).await;
        if let Ok(data) = &data {
            self.index.observe(path, data);
        }
        data
    }

    pub async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> {
        delete_key_etcd(ctx, &self.client, path).await?;
        if let Some(removed) = self.kept_removal(path) {
            delete_key_etcd(ctx, &self.client, &removed).await?;
        }
        self.index.forget(path);
        Ok(())
    }

    pub async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, _: i64) -> Result<()> {
        self.load_policy_doc(ctx, policy, map).await
    }

    pub async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        let data = self.load_iam_config_bytes(ctx, &get_policy_doc_path(policy)).await.map_err(|err| absent_as(err, IamError::NoSuchPolicy))?;

        let mut policy_doc = PolicyDoc::default();
        policy_doc.parse_json(&data)?;

        if policy_doc.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }
        policy_doc.policy = whole_built_in(policy, std::mem::take(&mut policy_doc.policy));
        map.insert(policy.to_string(), policy_doc);
        Ok(())
    }

    pub async fn get_policy_doc_kv(&self, ctx: &Ctx, kvs: &KeyValue, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        let key = kvs.key.clone();
        let data = decrypt_data_with(&self.auth, ctx, &kvs.value, &key).await.map_err(|err| absent_as(err, IamError::NoSuchPolicy))?;

        let mut policy_doc = PolicyDoc::default();
        policy_doc.parse_json(&data)?;

        self.index.observe(&key, &data);
        let policy = extract_path_prefix_and_suffix(&key, IAM_CONFIG_POLICIES_PREFIX, &pathx::base(&key));
        if policy_doc.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }
        policy_doc.policy = whole_built_in(&policy, std::mem::take(&mut policy_doc.policy));
        map.insert(policy, policy_doc);
        Ok(())
    }

    pub async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        // Bound the etcd read without shortening the caller's decryption budget.
        let bounded_ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
        let _cancel = scopeguard::guard((), |_| bounded_ctx.cancel());
        //  Retrieve all keys and values to avoid too many calls to etcd in case of
        //  a large number of policies
        let entries = self.records_below(ctx, IAM_CONFIG_POLICIES_PREFIX, false).await?;

        // Parse all values to construct the policies data model.
        for entry in entries.iter() {
            if let Some(error) = ctx.err() {
                return Err(error.into());
            }
            if let Err(error) = self.get_policy_doc_kv(ctx, entry, map).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) {
                    return Err(error);
                }
        }
        ctx.err().map_or(Ok(()), |error| Err(error.into()))
    }

    pub(super) async fn get_user_kv(&self, ctx: &Ctx, user_entry: &KeyValue, key_space: UserKeySpace<'_>, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        let mut identity = UserIdentity::default();
        let key = user_entry.key.clone();
        self.decode_iam_config(ctx, &mut identity, &user_entry.value, &key).await.map_err(|err| absent_as(err, IamError::NoSuchUser))?;
        let user = extract_path_prefix_and_suffix(&key, key_space.base_prefix, &pathx::base(&key));
        self.add_user(ctx, UserRef { name: &user, user_type: key_space.user_type }, identity, map).await
    }

    pub(super) async fn add_user(&self, ctx: &Ctx, user: UserRef<'_>, mut identity: UserIdentity, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        if identity.deleted {
            if user.user_type == STS_USER && !identity.expires_at.is_zero() && utc_now().is_after(&identity.expires_at) {
                best_effort_iam_expiration(&self.auth, ctx, self, &get_user_identity_path(user.name, user.user_type)).await;
            }
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        }
        if identity.credentials.is_expired() {
            best_effort_iam_expiration(&self.auth, ctx, self, &get_user_identity_path(user.name, user.user_type)).await;
            return Ok(());
        }
        if !self.complete_identity(ctx, user.name, &mut identity).await? {
            return Ok(());
        }
        map.insert(user.name.to_string(), identity);
        Ok(())
    }

    // Fills in what the stored record leaves out and checks the revision of the parent; false when the identity is to
    // be skipped because its token cannot be read now.
    pub(super) async fn complete_identity(&self, ctx: &Ctx, user: &str, identity: &mut UserIdentity) -> Result<bool> {
        if identity.credentials.access_key.is_empty() {
            identity.credentials.access_key = user.to_string();
        }
        if !identity.credentials.session_token.is_empty() {
            let Ok(jwt_claims) = extract_jwt_claims(&self.auth, identity) else {
                // A temporarily unavailable signing key is not proof of expiration.
                return Ok(false);
            };
            identity.credentials.claims = jwt_claims.map().into_iter().collect();
        }
        check_iam_parent_revision(&self.auth, ctx, self, &identity.credentials).await.map_err(absent_when_stale)?;
        if identity.credentials.description.is_empty() {
            identity.credentials.description = identity.credentials.comment.clone();
        }
        Ok(true)
    }

    // The stored record of a user (a tombstone included).
    pub(super) async fn load_user_identity(&self, ctx: &Ctx, user: UserRef<'_>) -> Result<UserIdentity> {
        let mut identity = UserIdentity::default();
        self.load_iam_config(ctx, &mut identity, &get_user_identity_path(user.name, user.user_type)).await.map_err(|err| absent_as(err, IamError::NoSuchUser))?;
        Ok(identity)
    }
}
