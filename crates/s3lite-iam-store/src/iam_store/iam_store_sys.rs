use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::iam::{
    GroupInfo, get_policy_doc_path,
    get_user_identity_path,
};
use s3lite_ports::cmd::iam_cache::{IamCache, IamMappingLoader, new_iam_cache};
use crate::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_time::Timestamp;
use crate::iam_store::iam_format_policy_cache::{remove_policy_from_cache, set_default_canned_policies};

// IAMStoreSys contains IAMStorageAPI to add higher-level methods on the storage
// layer.
pub struct IAMStoreSys {
    pub iam_storage_api: Arc<dyn IAMStorageAPI>, // embedded interface

    // Serialize cache writers independently of readers, so persistence can
    // release the cache lock without another writer invalidating its state.
    // It is an async mutex: a writer holds it across its storage awaits, and a queued writer must wait for it without
    // parking an async worker (with every worker parked on this mutex the holder could never be polled again).
    pub write_mu: Arc<tokio::sync::Mutex<()>>,

    pub group: Option<Arc<s3lite_rt::singleflight::Group<std::result::Result<(), s3lite_errkit::Shared>>>>,
    pub policy: Option<Arc<s3lite_rt::singleflight::Group<std::result::Result<Vec<String>, s3lite_errkit::Shared>>>>,

    pub auth: AuthCtx<'static>,
}

// The reference embeds IAMStorageAPI: promote its methods.
impl std::ops::Deref for IAMStoreSys {
    type Target = dyn IAMStorageAPI;
    fn deref(&self) -> &Self::Target {
        &*self.iam_storage_api
    }
}

// *IAMStoreSys satisfies iamMappingLoader through the embedded IAMStorageAPI.
#[async_trait::async_trait]
impl IamMappingLoader for IAMStoreSys {
    fn get_users_sys_type(&self) -> UsersSysType {
        self.iam_storage_api.get_users_sys_type()
    }
    async fn load_group(&self, ctx: &Ctx, group: &str, map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        self.iam_storage_api.load_group(ctx, group, map).await
    }
    async fn load_mapped_policy(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, mapping: &MappedPolicyMap) -> Result<()> {
        self.iam_storage_api.load_mapped_policy(ctx, key, mapping).await
    }
}

impl IAMStoreSys {
    // Bootstrap progress is traced on the first load only.
    pub(super) fn trace_first_load(&self, first_time: bool, message: &str) {
        if first_time {
            bootstrap_trace_msg(&self.auth, message);
        }
    }

    // LoadIAMCache reads all IAM items and populates a new iamCache object and
    // replaces the in-memory cache object.
    pub async fn load_iam_cache(&self, ctx: &Ctx, first_time: bool) -> Result<()> {
        let ctx = with_iam_expiration_cleanup(ctx);
        self.trace_first_load(first_time, "loading IAM data");
        self.finish_kept_removals(&ctx).await;

        let mut new_cache = new_iam_cache();
        new_cache.revisions = Some(self.revision_index());

        let loaded_at = Timestamp::now();

        if let Some(iam_os) = self.iam_storage_api.as_any().downcast_ref::<IAMObjectStore>() {
            iam_os.load_all_from_obj_store(&ctx, &mut new_cache, first_time).await?;
        } else {
            // Only non-object IAM store (i.e. only etcd backend).
            self.load_all_from_key_value_store(&ctx, &mut new_cache, first_time).await?;
        }

        let names: Vec<String> = new_cache.iam_policy_docs_map.keys().cloned().collect();
        for name in names {
            if self.revision_index().get(&get_policy_doc_path(&name)).deleted {
                remove_policy_from_cache(&name, &mut new_cache.iam_policy_docs_map);
            }
        }

        let mut cache = self.lock().await;
        Self::swap_in_loaded_cache(&mut cache, &new_cache, loaded_at, first_time);

        // Revision loading is independent of cache replacement. Even if ongoing
        // IAM writes defer the full swap, a missed STS notification must converge.
        let keys: Vec<String> = cache.iam_sts_accounts_map.keys().cloned().collect();
        for key in keys {
            if self.revision_index().get(&get_user_identity_path(&key, STS_USER)).deleted {
                cache.iam_sts_accounts_map.remove(&key);
            }
        }

        Ok(())
    }

    // The non-object backend loads every IAM item one kind at a time.
    pub(super) async fn load_all_from_key_value_store(&self, ctx: &Ctx, new_cache: &mut IamCache, first_time: bool) -> Result<()> {
        self.trace_first_load(first_time, "loading policy documents");
        self.load_policy_docs(ctx, &mut new_cache.iam_policy_docs_map).await?;

        // Sets default canned policies, if none are set.
        set_default_canned_policies(&mut new_cache.iam_policy_docs_map);

        if self.get_users_sys_type() == SRV_USERS_SYS_TYPE {
            self.trace_first_load(first_time, "loading regular users");
            self.load_users(ctx, REG_USER, &mut new_cache.iam_users_map).await?;
            self.trace_first_load(first_time, "loading regular groups");
            self.load_groups(ctx, &mut new_cache.iam_groups_map).await?;
        }

        self.trace_first_load(first_time, "loading user policy mapping");
        // load polices mapped to users
        self.load_mapped_policies(ctx, REG_USER, false, &new_cache.iam_user_policy_map).await?;
        // External-IDP mappings are durable authorization records even when
        // no local service account currently refers to their parent.
        self.load_mapped_policies(ctx, STS_USER, false, &new_cache.iam_sts_policy_map).await?;

        self.trace_first_load(first_time, "loading group policy mapping");
        // load policies mapped to groups
        self.load_mapped_policies(ctx, REG_USER, true, &new_cache.iam_group_policy_map).await?;

        self.trace_first_load(first_time, "loading service accounts");
        // load service accounts
        self.load_users(ctx, SVC_USER, &mut new_cache.iam_users_map).await?;
        // Rebuild STS revisions as well: a missed etcd watch event must not
        // leave a cached token valid or hide its tombstone after a restart.
        self.load_users(ctx, STS_USER, &mut new_cache.iam_sts_accounts_map).await?;

        new_cache.build_user_group_memberships();
        Ok(())
    }

    // We should only update the in-memory cache if there were no changes
    // to the in-memory cache since the disk loading began. If there
    // were changes to the in-memory cache we should wait for the next
    // cycle until we can safely update the in-memory cache.
    //
    // An in-memory cache must be replaced only if we know for sure that the
    // values loaded from disk are not stale. They might be stale if the
    // cached.updatedAt is more recent than the refresh cycle began.
    pub(super) fn swap_in_loaded_cache(cache: &mut IamCache, new_cache: &IamCache, loaded_at: Timestamp, first_time: bool) {
        if !(cache.updated_at.is_before(&loaded_at) || first_time) {
            return;
        }
        // No one has updated anything since the config was loaded,
        // so we just replace whatever is on the disk into memory.
        cache.iam_group_policy_map = new_cache.iam_group_policy_map.clone();
        cache.iam_groups_map = new_cache.iam_groups_map.clone();
        cache.iam_policy_docs_map = new_cache.iam_policy_docs_map.clone();
        cache.iam_user_group_memberships = new_cache.iam_user_group_memberships.clone();
        cache.iam_user_policy_map = new_cache.iam_user_policy_map.clone();
        cache.iam_users_map = new_cache.iam_users_map.clone();
        // For STS policy map, we need to merge the new cache with the existing
        // cache because the periodic IAM reload is partial. The periodic load
        // here is to account for STS policy mapping changes that should apply
        // for service accounts derived from such STS accounts (i.e. LDAP STS
        // accounts).
        for (name, mapped_policy) in snapshot(&new_cache.iam_sts_policy_map) {
            cache.iam_sts_policy_map.insert(name, mapped_policy);
        }

        cache.updated_at = Timestamp::now();
    }
}
