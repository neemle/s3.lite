use super::*;

#[derive(Default)]
pub(in super::super) struct TestDirectory {
    pub(in super::super) initialized: bool,
    pub(in super::super) lookup_unavailable: bool,
    pub(in super::super) users: HashMap<String, UserIdentity>,
    pub(in super::super) users_sys_type: UsersSysType,
    pub(in super::super) allowed: Option<policy::Action>,
    pub(in super::super) decisions: Mutex<Vec<policy::Args>>,
    pub(in super::super) batches: Mutex<Vec<Vec<u8>>>,
    pub(in super::super) ldap: RwLock<ldap::Config>,
    pub(in super::super) open_id: RwLock<openid::Config>,
    pub(in super::super) tls: RwLock<tls::Config>,
}

s3lite_host_ports::impl_hub_any!(TestDirectory);

#[async_trait::async_trait]
impl IamRevisionProtocol for TestDirectory {
    async fn peer_iam_revisions(
        &self,
        app: &'static AppState,
        _: &Ctx,
        batch_json: &[u8],
    ) -> Result<IamRevisionsReply> {
        self.batches.lock().push(batch_json.to_vec());
        Ok(IamRevisionsReply {
            node: app.cells.rt.local_node_name.read().clone(),
            ..Default::default()
        })
    }
}

#[async_trait::async_trait]
impl UserAdministration for TestDirectory {
    async fn create_user(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _user_request: admin_types::AddOrUpdateUserReq,
    ) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(create_user))
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(delete_user))
    }

    async fn set_user_status(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _status: admin_types::AccountStatus,
    ) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(set_user_status))
    }

    async fn get_user_info(&self, _ctx: &Ctx, _name: &str) -> Result<admin_types::UserInfo> {
        panic!("unexpected IAM call to {}", stringify!(get_user_info))
    }

    async fn list_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("unexpected IAM call to {}", stringify!(list_users))
    }
}

#[async_trait::async_trait]
impl ServiceAccountAdministration for TestDirectory {
    async fn new_service_account(
        &self,
        _ctx: &Ctx,
        _parent_user: &str,
        _groups: Vec<String>,
        _options: NewServiceAccountOpts,
    ) -> Result<(auth::Credentials, Timestamp)> {
        panic!("unexpected IAM call to {}", stringify!(new_service_account))
    }

    async fn update_service_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _options: UpdateServiceAccountOpts,
    ) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(update_service_account))
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(delete_service_account))
    }

    async fn get_service_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_service_account))
    }

    async fn list_service_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        panic!("unexpected IAM call to {}", stringify!(list_service_accounts))
    }
}

#[async_trait::async_trait]
impl TemporaryCredentials for TestDirectory {
    async fn set_temp_user(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _cred: auth::Credentials,
        _policy_name: &str,
    ) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(set_temp_user))
    }

    async fn get_temporary_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_temporary_account))
    }

    async fn list_sts_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        panic!("unexpected IAM call to {}", stringify!(list_sts_accounts))
    }

    async fn revoke_tokens(&self, _ctx: &Ctx, _access_key: &str, _token_revoke_type: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(revoke_tokens))
    }

    async fn list_all_access_keys(&self, _ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        panic!("unexpected IAM call to {}", stringify!(list_all_access_keys))
    }
}

#[async_trait::async_trait]
impl GroupAdministration for TestDirectory {
    async fn add_users_to_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(add_users_to_group))
    }

    async fn remove_users_from_group(
        &self,
        _ctx: &Ctx,
        _group: &str,
        _members: Vec<String>,
    ) -> (Timestamp, Result<()>) {
        panic!("unexpected IAM call to {}", stringify!(remove_users_from_group))
    }

    async fn set_group_status(&self, _ctx: &Ctx, _group: &str, _enabled: bool) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(set_group_status))
    }

    async fn get_group_description(&self, _group: &str) -> Result<admin_types::GroupDesc> {
        panic!("unexpected IAM call to {}", stringify!(get_group_description))
    }

    async fn list_groups(&self, _ctx: &Ctx) -> Result<Vec<String>> {
        panic!("unexpected IAM call to {}", stringify!(list_groups))
    }
}

#[async_trait::async_trait]
impl IamLifecycle for TestDirectory {
    fn initialized(&self) -> bool {
        self.initialized
    }

    fn ready_for_decisions(&self) -> bool {
        self.initialized && !self.lookup_unavailable
    }

    async fn initialize(
        self: Arc<Self>,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _etcd_client: Option<Arc<EtcdClient>>,
        _iam_refresh_interval: Duration,
    ) {
        panic!("unexpected IAM call to {}", stringify!(initialize))
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for TestDirectory {
    async fn is_allowed(&self, args: policy::Args) -> bool {
        let allowed = self.allowed.as_ref() == Some(&args.action);
        self.decisions.lock().push(args);
        allowed
    }

    async fn does_policy_allow(&self, _policy: &str, _args: policy::Args) -> bool {
        panic!("unexpected IAM call to {}", stringify!(does_policy_allow))
    }

    async fn policy_sets_for_explicit_deny(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        panic!("unexpected IAM call to {}", stringify!(policy_sets_for_explicit_deny))
    }

    async fn unread_tag_policy_sets(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        panic!("unexpected IAM call to {}", stringify!(unread_tag_policy_sets))
    }
}

#[async_trait::async_trait]
impl IamSecretKeys for TestDirectory {
    async fn load_secret_key(
        &self,
        _ctx: &Ctx,
        user: &str,
        user_type: s3lite_types::reloc::iam::IAMUserType,
    ) -> Result<String> {
        assert_eq!(user_type, s3lite_types::reloc::iam::SVC_USER);
        let account = self.users.get(user).ok_or(IamError::NoSuchUser)?;
        Ok(account.credentials.secret_key.clone())
    }
}

#[async_trait::async_trait]
impl CredentialLookup for TestDirectory {
    async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        if self.lookup_unavailable {
            return Err(IamError::IAMNotInitialized.into());
        }
        Ok(self.get_user(ctx, access_key).await)
    }

    async fn get_user(&self, _ctx: &Ctx, access_key: &str) -> (UserIdentity, bool) {
        let user = self.users.get(access_key).cloned().unwrap_or_default();
        let valid = user.credentials.is_valid();
        (user, valid)
    }

    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        if self.lookup_unavailable {
            return Err(IamError::IAMNotInitialized.into());
        }
        Ok(match self.users.get(access_key) {
            Some(user) => (user.clone(), true),
            None => (UserIdentity::default(), false),
        })
    }

    fn is_temp_user(&self, _name: &str) -> Result<(bool, String)> {
        panic!("unexpected IAM call to {}", stringify!(is_temp_user))
    }

    fn is_service_account(&self, _name: &str) -> Result<(bool, String)> {
        panic!("unexpected IAM call to {}", stringify!(is_service_account))
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for TestDirectory {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        panic!("unexpected IAM call to {}", stringify!(notify_for_user))
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        panic!("unexpected IAM call to {}", stringify!(notify_for_service_account))
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        panic!("unexpected IAM call to {}", stringify!(notify_for_group))
    }
}
