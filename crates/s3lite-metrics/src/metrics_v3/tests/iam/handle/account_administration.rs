use super::*;

impl IamRevocationRecords for IamMetricsHandle {
    fn revocation_record_count(&self) -> Option<usize> {
        self.revocation_records
    }
}

impl IamRefreshStatistics for IamMetricsHandle {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        self.last_refresh
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        self.last_duration_ms
    }

    fn total_refresh_successes(&self) -> u64 {
        self.refresh_successes
    }

    fn total_refresh_failures(&self) -> u64 {
        self.refresh_failures
    }
}

#[async_trait::async_trait]
impl IamRevisionProtocol for IamMetricsHandle {
    async fn peer_iam_revisions(
        &self,
        _app: &'static AppState,
        _ctx: &Ctx,
        _batch_json: &[u8],
    ) -> Result<IamRevisionsReply> {
        panic!("a metrics read must not invoke the IAM revision protocol");
    }
}

#[async_trait::async_trait]
impl UserAdministration for IamMetricsHandle {
    async fn create_user(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _user_request: admin_types::AddOrUpdateUserReq,
    ) -> Result<Timestamp> {
        panic!("a metrics read must not call create_user");
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        panic!("a metrics read must not call delete_user");
    }

    async fn set_user_status(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _status: admin_types::AccountStatus,
    ) -> Result<Timestamp> {
        panic!("a metrics read must not call set_user_status");
    }

    async fn get_user_info(&self, _ctx: &Ctx, _name: &str) -> Result<admin_types::UserInfo> {
        panic!("a metrics read must not call get_user_info");
    }

    async fn list_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("a metrics read must not call list_users");
    }
}

#[async_trait::async_trait]
impl ServiceAccountAdministration for IamMetricsHandle {
    async fn new_service_account(
        &self,
        _ctx: &Ctx,
        _parent_user: &str,
        _groups: Vec<String>,
        _options: NewServiceAccountOpts,
    ) -> Result<(auth::Credentials, Timestamp)> {
        panic!("a metrics read must not call new_service_account");
    }

    async fn update_service_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _options: UpdateServiceAccountOpts,
    ) -> Result<Timestamp> {
        panic!("a metrics read must not call update_service_account");
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        panic!("a metrics read must not call delete_service_account");
    }

    async fn get_service_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        panic!("a metrics read must not call get_service_account");
    }

    async fn list_service_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        panic!("a metrics read must not call list_service_accounts");
    }
}

#[async_trait::async_trait]
impl TemporaryCredentials for IamMetricsHandle {
    async fn set_temp_user(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
        _cred: auth::Credentials,
        _policy_name: &str,
    ) -> Result<Timestamp> {
        panic!("a metrics read must not call set_temp_user");
    }

    async fn get_temporary_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        panic!("a metrics read must not call get_temporary_account");
    }

    async fn list_sts_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        panic!("a metrics read must not call list_sts_accounts");
    }

    async fn revoke_tokens(&self, _ctx: &Ctx, _access_key: &str, _token_revoke_type: &str) -> Result<()> {
        panic!("a metrics read must not call revoke_tokens");
    }

    async fn list_all_access_keys(&self, _ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        panic!("a metrics read must not call list_all_access_keys");
    }
}

#[async_trait::async_trait]
impl GroupAdministration for IamMetricsHandle {
    async fn add_users_to_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> Result<Timestamp> {
        panic!("a metrics read must not call add_users_to_group");
    }

    async fn remove_users_from_group(
        &self,
        _ctx: &Ctx,
        _group: &str,
        _members: Vec<String>,
    ) -> (Timestamp, Result<()>) {
        panic!("a metrics read must not call remove_users_from_group");
    }

    async fn set_group_status(&self, _ctx: &Ctx, _group: &str, _enabled: bool) -> Result<Timestamp> {
        panic!("a metrics read must not call set_group_status");
    }

    async fn get_group_description(&self, _group: &str) -> Result<admin_types::GroupDesc> {
        panic!("a metrics read must not call get_group_description");
    }

    async fn list_groups(&self, _ctx: &Ctx) -> Result<Vec<String>> {
        panic!("a metrics read must not call list_groups");
    }
}

#[async_trait::async_trait]
impl IamLifecycle for IamMetricsHandle {
    fn initialized(&self) -> bool {
        panic!("a metrics read must not call initialized");
    }

    fn ready_for_decisions(&self) -> bool {
        panic!("a metrics read must not call ready_for_decisions");
    }

    async fn initialize(
        self: Arc<Self>,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _etcd_client: Option<Arc<EtcdClient>>,
        _iam_refresh_interval: Duration,
    ) {
        panic!("a metrics read must not call initialize");
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for IamMetricsHandle {
    async fn is_allowed(&self, args: policy::Args) -> bool {
        let scrape = self
            .scrape_policy
            .as_ref()
            .expect("the collector should only read statistics");
        scrape.checks.lock().push(args);
        scrape.allow
    }

    async fn does_policy_allow(&self, _policy: &str, _args: policy::Args) -> bool {
        panic!("a metrics read must not call does_policy_allow");
    }

    async fn policy_sets_for_explicit_deny(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        panic!("a metrics read must not call policy_sets_for_explicit_deny");
    }

    async fn unread_tag_policy_sets(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        panic!("a metrics read must not call unread_tag_policy_sets");
    }
}

#[async_trait::async_trait]
impl IamSecretKeys for IamMetricsHandle {
    async fn load_secret_key(
        &self,
        _ctx: &Ctx,
        _user: &str,
        _user_type: s3lite_types::reloc::iam::IAMUserType,
    ) -> Result<String> {
        panic!("a metrics read must not call load_secret_key");
    }
}
