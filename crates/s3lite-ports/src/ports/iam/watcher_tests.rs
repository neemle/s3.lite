use super::*;

struct UnwatchedStore;

#[async_trait::async_trait]
impl IAMStorageAPI for UnwatchedStore {
    fn as_any(&self) -> &dyn Any {
        panic!("unexpected IAM storage operation as_any")
    }

    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> {
        panic!("unexpected IAM storage operation cache_lock")
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        panic!("unexpected IAM storage operation get_users_sys_type")
    }

    async fn load_policy_doc(&self, _ctx: &Ctx, _policy: &str, _map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        panic!("unexpected IAM storage operation load_policy_doc")
    }

    async fn load_policy_doc_with_retry(
        &self,
        _ctx: &Ctx,
        _policy: &str,
        _map: &mut HashMap<String, PolicyDoc>,
        _retries: i64,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_policy_doc_with_retry")
    }

    async fn load_policy_docs(&self, _ctx: &Ctx, _map: &mut HashMap<String, PolicyDoc>) -> Result<()> {
        panic!("unexpected IAM storage operation load_policy_docs")
    }

    async fn load_user(
        &self,
        _ctx: &Ctx,
        _user: &str,
        _user_type: IAMUserType,
        _map: &mut HashMap<String, UserIdentity>,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_user")
    }

    async fn load_secret_key(&self, _ctx: &Ctx, _user: &str, _user_type: IAMUserType) -> Result<String> {
        panic!("unexpected IAM storage operation load_secret_key")
    }

    async fn load_users(
        &self,
        _ctx: &Ctx,
        _user_type: IAMUserType,
        _map: &mut HashMap<String, UserIdentity>,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_users")
    }

    async fn load_group(&self, _ctx: &Ctx, _group: &str, _map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        panic!("unexpected IAM storage operation load_group")
    }

    async fn load_groups(&self, _ctx: &Ctx, _map: &mut HashMap<String, GroupInfo>) -> Result<()> {
        panic!("unexpected IAM storage operation load_groups")
    }

    async fn load_mapped_policy(
        &self,
        _ctx: &Ctx,
        _key: MappedPolicyKey<'_>,
        _mapping: &MappedPolicyMap,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_mapped_policy")
    }

    async fn load_mapped_policy_with_retry(
        &self,
        _ctx: &Ctx,
        _key: MappedPolicyKey<'_>,
        _mapping: &MappedPolicyMap,
        _retries: i64,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_mapped_policy_with_retry")
    }

    async fn load_mapped_policies(
        &self,
        _ctx: &Ctx,
        _user_type: IAMUserType,
        _is_group: bool,
        _mapping: &MappedPolicyMap,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation load_mapped_policies")
    }

    async fn save_iam_config(
        &self,
        _ctx: &Ctx,
        _item: &(dyn Any + Send + Sync),
        _path: &str,
        _opts: Vec<Options>,
    ) -> Result<()> {
        panic!("unexpected IAM storage operation save_iam_config")
    }

    async fn load_iam_config(&self, _ctx: &Ctx, _item: &mut (dyn Any + Send + Sync), _path: &str) -> Result<()> {
        panic!("unexpected IAM storage operation load_iam_config")
    }

    async fn delete_iam_config(&self, _ctx: &Ctx, _path: &str) -> Result<()> {
        panic!("unexpected IAM storage operation delete_iam_config")
    }

    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        panic!("unexpected IAM storage operation revision_index")
    }
}

#[test]
fn a_store_without_watch_support_exposes_no_watcher() {
    let storage: Arc<dyn IAMStorageAPI> = Arc::new(UnwatchedStore);
    assert!(storage.as_watcher().is_none());
}
