use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::any::Any;
use crate::internal::{config, kms};
use crate::domain::kernel::pathx;
use crate::iam_object_store::iam_config::{absent_as, iam_config_name_unstorable, list_iam_config_items};
use crate::removed_records::{is_removal, removals_are_real};
use crate::iam_store::{SharedForm, record_bytes};
use s3lite_types::reloc::iam::{shared_policy_form, whole_built_in};

// github.com/json-iterator/go (ConfigCompatibleWithStandardLibrary: MarshalAny/UnmarshalAny)




// IAMObjectStore implements IAMStorageAPI
pub struct IAMObjectStore {
    // Protect access to storage within the current server.
    // sync.RWMutex (embedded) + *iamCache (embedded): the lock owns the cache.
    pub iam_cache: Arc<parking_lot::RwLock<IamCache>>,
    pub index: Arc<IamRevisionIndex>,

    pub users_sys_type: UsersSysType,

    pub obj_api: Option<Arc<dyn ObjectLayer>>,

    // A phase of a cache load that takes longer than this is logged.
    pub slow_load_after: Duration,

    pub auth: AuthCtx<'static>,
}

// NOTE(port): impl IAMStorageAPI for IAMObjectStore delegating to the inherent methods above.
#[async_trait::async_trait]
impl IAMStorageAPI for IAMObjectStore {
    fn as_any(&self) -> &dyn Any { self }
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> { &self.iam_cache }
    fn get_users_sys_type(&self) -> UsersSysType { IAMObjectStore::get_users_sys_type(self) }
    async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { IAMObjectStore::load_policy_doc(self, ctx, policy, map).await }
    async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, retries: i64) -> Result<()> { IAMObjectStore::load_policy_doc_with_retry(self, ctx, policy, map, retries).await }
    async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> { IAMObjectStore::load_policy_docs(self, ctx, map).await }
    async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { IAMObjectStore::load_user(self, ctx, user, user_type, map).await }
    async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> { IAMObjectStore::load_secret_key(self, ctx, user, user_type).await }
    async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> { IAMObjectStore::load_users(self, ctx, user_type, map).await }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> { IAMObjectStore::load_group(self, ctx, group, map).await }
    async fn load_groups(&self, ctx: &Ctx, map: &mut HashMap<String, GroupInfo>) -> Result<()> { IAMObjectStore::load_groups(self, ctx, map).await }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> { IAMObjectStore::load_mapped_policy(self, ctx, key, mapping).await }
    async fn load_mapped_policy_with_retry(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap, retries: i64) -> Result<()> { IAMObjectStore::load_mapped_policy_with_retry(self, ctx, key, mapping, retries).await }
    async fn load_mapped_policies(&self, ctx: &Ctx, user_type: IAMUserType, is_group: bool, mapping: &MappedPolicyMap) -> Result<()> { IAMObjectStore::load_mapped_policies(self, ctx, user_type, is_group, mapping).await }
    async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), path: &str, opts: Vec<Options>) -> Result<()> { IAMObjectStore::save_iam_config(self, ctx, item, path, opts).await }
    async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), path: &str) -> Result<()> { IAMObjectStore::load_iam_config(self, ctx, item, path).await }
    async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> { IAMObjectStore::delete_iam_config(self, ctx, path).await }
    fn revision_index(&self) -> Arc<IamRevisionIndex> { IAMObjectStore::revision_index(self) }
}

impl IAMObjectStore {
    // objAPI accessor (the reference field may be nil)
    pub fn api(&self) -> &dyn ObjectLayer {
        self.obj_api.as_ref().unwrap().as_ref()
    }

    // The object layer, for a listing that outlives the borrow of the store.
    pub(super) fn shared_api(&self) -> Arc<dyn ObjectLayer> {
        self.obj_api.clone().unwrap()
    }

    pub fn revision_index(&self) -> Arc<IamRevisionIndex> { self.index.clone() }

    pub fn get_users_sys_type(&self) -> UsersSysType {
        self.users_sys_type.clone()
    }

    pub async fn save_iam_config(&self, ctx: &Ctx, item: &(dyn Any + Send + Sync), obj_path: &str, _opts: Vec<Options>) -> Result<()> {
        let sys_dirs = self.auth.host.node.sys_dirs();
        if iam_config_name_unstorable(obj_path, &sys_dirs) {
            // What a single drive reports for the same key.
            return Err(ObjectNameInvalid { bucket: sys_dirs.meta().to_string(), object: obj_path.to_string(), ..Default::default() }.into());
        }
        let shared_form = removals_are_real(self.api().sys_dirs()).then_some(shared_policy_form as SharedForm);
        let mut data = record_bytes(obj_path, item, shared_form)?;
        let plain = data.clone();
        let gkms = self.auth.kms();
        if let Some(gkms) = gkms {
            data = config::encrypt_bytes(&gkms, &data, &kms::Context::from([
                (sys_dirs.meta().to_string(), pathx::join(&[sys_dirs.meta(), obj_path])),
            ])).await?;
        }
        match self.kept_removal(obj_path).filter(|_| is_removal(item)) {
            // the record goes before its removal is noted: nothing is hidden here while the original can still use it
            Some(removed) => {
                delete_config(ctx, &self.api(), obj_path).await?;
                save_config(ctx, &self.api(), &removed, &data).await?;
            }
            None => save_config(ctx, &self.api(), obj_path, &data).await?,
        }
        self.index.observe(obj_path, &plain);
        Ok(())
    }

    pub async fn load_iam_config_bytes_with_metadata(&self, ctx: &Ctx, obj_path: &str) -> (Vec<u8>, ObjectInfo, Result<()>) {
        if iam_config_name_unstorable(obj_path, &self.auth.host.node.sys_dirs()) {
            // A missing record, not a storage failure: lookups of the
            // identity proceed, while saving its record still fails.
            return (Vec::new(), ObjectInfo::default(), Err(anyhow::Error::new(ConfigError::NotFound)));
        }
        let (data, metadata) = match self.read_record(ctx, obj_path).await {
            Ok(read) => read,
            Err(err) => return (Vec::new(), ObjectInfo::default(), Err(err)),
        };
        let data = match decrypt_data_with(&self.auth, ctx, &data, obj_path).await {
            Ok(decrypted) => decrypted,
            Err(err) => return (Vec::new(), metadata, Err(err)),
        };
        self.index.observe(obj_path, &data);
        (data, metadata, Ok(()))
    }

    pub async fn load_iam_config(&self, ctx: &Ctx, item: &mut (dyn Any + Send + Sync), obj_path: &str) -> Result<()> {
        let (data, _, error) = self.load_iam_config_bytes_with_metadata(ctx, obj_path).await;
        error?;
        unmarshal_iam_any(&data, item)
    }

    pub async fn delete_iam_config(&self, ctx: &Ctx, path: &str) -> Result<()> {
        match self.kept_removal(path) {
            Some(removed) => {
                delete_config(ctx, &self.api(), path).await?;
                delete_config(ctx, &self.api(), &removed).await?;
            }
            None => delete_config(ctx, &self.api(), path).await?,
        }
        self.index.forget(path);
        Ok(())
    }

    // Counts one failed attempt of a retried load: the error ends the retries when none are left, else the load pauses.
    pub(super) async fn pause_before_retry(retries: &mut i64, err: Error) -> Result<()> {
        *retries -= 1;
        if *retries <= 0 {
            return Err(err);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        Ok(())
    }

    // The policy document of a stored record: parsed, tombstones are absent, and a record of the old version (without
    // any timestamp info) takes the mod time of its file as create and update date.
    pub(super) fn policy_doc_of_record(name: &str, data: &[u8], info: &ObjectInfo) -> Result<PolicyDoc> {
        let mut policy_doc = PolicyDoc::default();
        policy_doc.parse_json(data)?;

        if policy_doc.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchPolicy));
        }

        if policy_doc.version == 0 {
            policy_doc.create_date = info.mod_time.clone();
            policy_doc.update_date = info.mod_time.clone();
        }
        policy_doc.policy = whole_built_in(name, std::mem::take(&mut policy_doc.policy));
        Ok(policy_doc)
    }

    pub async fn load_policy_doc_with_retry(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>, mut retries: i64) -> Result<()> {
        loop {
            let (data, info, loaded) = self.load_iam_config_bytes_with_metadata(ctx, &get_policy_doc_path(policy)).await;
            match loaded {
                Ok(()) => {
                    map.insert(policy.to_string(), Self::policy_doc_of_record(policy, &data, &info)?);
                    return Ok(());
                }
                Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => return Err(anyhow::Error::new(IamError::NoSuchPolicy)),
                Err(err) => Self::pause_before_retry(&mut retries, err).await?,
            }
        }
    }

    pub async fn load_policy(&self, ctx: &Ctx, policy: &str) -> (PolicyDoc, Result<()>) {
        let (data, info, loaded) = self.load_iam_config_bytes_with_metadata(ctx, &get_policy_doc_path(policy)).await;
        let parse = |()| Self::policy_doc_of_record(policy, &data, &info);
        let loaded = loaded.map_err(|err| absent_as(err, IamError::NoSuchPolicy)).and_then(parse);
        match loaded {
            Ok(policy_doc) => (policy_doc, Ok(())),
            Err(err) => (PolicyDoc::default(), Err(err)),
        }
    }

    pub async fn load_policy_doc(&self, ctx: &Ctx, policy: &str, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        let (policy_doc, error) = self.load_policy(ctx, policy).await;
        error?;
        map.insert(policy.to_string(), policy_doc);
        Ok(())
    }

    pub async fn load_policy_docs(&self, ctx: &Ctx, map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.shared_api(), IAM_CONFIG_POLICIES_PREFIX);
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }

            let policy_name = pathx::dir(&item.item);
            if let Err(error) = self.load_policy_doc(&ctx, &policy_name, map).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchPolicy) {
                    return Err(error);
                }
        }
        ctx.err().map_or(Ok(()), |error| Err(error.into()))
    }
}
