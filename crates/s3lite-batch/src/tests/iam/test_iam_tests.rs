use super::*;

// The identity store a batch job submitter is resolved against. Batch code asks it four questions: may IAM
// decide at all (`ready_for_decisions`), what does the submitter's access key hold now (`check_key`), what does the
// cache say (`identity_record`), and what is the secret key that signs the session tokens of the global site
// (`load_secret_key`, only when site replication is on). Every other IAM operation belongs to the admin and peer
// paths: a batch job reaching one is a bug in the test.
#[derive(Default)]
pub(crate) struct TestIam {
    pub(crate) identities: RwLock<HashMap<String, UserIdentity>>,
    pub(crate) store_unreachable: bool,
    pub(crate) decisions_ready: bool,
}

s3lite_service_core::impl_hub_any!(TestIam);

impl TestIam {
    pub(super) fn unused(&self) -> ! {
        panic!("batch job code called an unrelated IAM operation");
    }

    // A loaded store holding one credential under `access_key`.
    pub(crate) fn holding(access_key: &str, identity: UserIdentity) -> Self {
        TestIam {
            identities: RwLock::new(HashMap::from([(access_key.to_string(), identity)])),
            store_unreachable: false,
            decisions_ready: true,
        }
    }

    // A store that has not loaded its records: the real IAMSys refuses a record lookup until it is initialized.
    pub(crate) fn not_initialized() -> Self {
        TestIam { decisions_ready: false, ..Default::default() }
    }

    // A loaded store that knows nothing: every lookup answers "no such credential".
    pub(crate) fn empty_and_ready() -> Self {
        TestIam { decisions_ready: true, ..Default::default() }
    }

    // A loaded store that cannot say anything right now: an outage, not a denial.
    pub(crate) fn unreachable() -> Self {
        TestIam { store_unreachable: true, decisions_ready: true, ..Default::default() }
    }

    fn cached(&self, access_key: &str) -> (UserIdentity, bool) {
        match self.identities.read().get(access_key) {
            Some(identity) => (identity.clone(), !identity.deleted),
            None => (UserIdentity::default(), false),
        }
    }
}

#[async_trait::async_trait]
impl CredentialLookup for TestIam {
    async fn check_key(&self, _ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        if self.store_unreachable {
            return Err(anyhow!("the identity store is not reachable"));
        }
        Ok(self.cached(access_key))
    }

    async fn get_user(&self, _ctx: &Ctx, _access_key: &str) -> (UserIdentity, bool) {
        self.unused()
    }

    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        if !self.initialized() {
            return Err(PeerError::ServerNotInitialized.into());
        }
        Ok(self.cached(access_key))
    }

    fn is_temp_user(&self, _name: &str) -> Result<(bool, String)> {
        self.unused()
    }

    fn is_service_account(&self, _name: &str) -> Result<(bool, String)> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamLifecycle for TestIam {
    fn initialized(&self) -> bool {
        self.decisions_ready
    }

    fn ready_for_decisions(&self) -> bool {
        self.decisions_ready
    }

    async fn initialize(
        self: Arc<Self>,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _etcd_client: Option<Arc<EtcdClient>>,
        _iam_refresh_interval: Duration,
    ) {
        self.unused()
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for TestIam {
    async fn is_allowed(&self, _args: policy::Args) -> bool {
        self.unused()
    }

    async fn does_policy_allow(&self, _policy: &str, _args: policy::Args) -> bool {
        self.unused()
    }

    async fn policy_sets_for_explicit_deny(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        self.unused()
    }

    async fn unread_tag_policy_sets(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamSecretKeys for TestIam {
    async fn load_secret_key(&self, _ctx: &Ctx, _user: &str, _user_type: IAMUserType) -> Result<String> {
        Err(anyhow!("the site replicator credential is not stored in this deployment"))
    }
}

#[async_trait::async_trait]
impl UserAdministration for TestIam {
    async fn create_user(&self, _ctx: &Ctx, _access_key: &str, _user_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp> {
        self.unused()
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        self.unused()
    }

    async fn set_user_status(&self, _ctx: &Ctx, _access_key: &str, _status: admin_types::AccountStatus) -> Result<Timestamp> {
        self.unused()
    }

    async fn get_user_info(&self, _ctx: &Ctx, _name: &str) -> Result<admin_types::UserInfo> {
        self.unused()
    }

    async fn list_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl ServiceAccountAdministration for TestIam {
    async fn new_service_account(
        &self,
        _ctx: &Ctx,
        _parent_user: &str,
        _groups: Vec<String>,
        _options: NewServiceAccountOpts,
    ) -> Result<(auth::Credentials, Timestamp)> {
        self.unused()
    }

    async fn update_service_account(&self, _ctx: &Ctx, _access_key: &str, _options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        self.unused()
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        self.unused()
    }

    async fn get_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        self.unused()
    }

    async fn list_service_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl TemporaryCredentials for TestIam {
    async fn set_temp_user(&self, _ctx: &Ctx, _access_key: &str, _cred: auth::Credentials, _policy_name: &str) -> Result<Timestamp> {
        self.unused()
    }

    async fn get_temporary_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        self.unused()
    }

    async fn list_sts_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        self.unused()
    }

    async fn revoke_tokens(&self, _ctx: &Ctx, _access_key: &str, _token_revoke_type: &str) -> Result<()> {
        self.unused()
    }

    async fn list_all_access_keys(&self, _ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl GroupAdministration for TestIam {
    async fn add_users_to_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> Result<Timestamp> {
        self.unused()
    }

    async fn remove_users_from_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> (Timestamp, Result<()>) {
        self.unused()
    }

    async fn set_group_status(&self, _ctx: &Ctx, _group: &str, _enabled: bool) -> Result<Timestamp> {
        self.unused()
    }

    async fn get_group_description(&self, _group: &str) -> Result<admin_types::GroupDesc> {
        self.unused()
    }

    async fn list_groups(&self, _ctx: &Ctx) -> Result<Vec<String>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl PolicyAdministration for TestIam {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        self.unused()
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        self.unused()
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        self.unused()
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        self.unused()
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        self.unused()
    }
}
