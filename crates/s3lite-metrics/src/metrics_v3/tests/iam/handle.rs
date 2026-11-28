use anyhow::Result;
use parking_lot::RwLock;
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_service_core::cmd::{AppState, IamRevisionProtocol};
use s3lite_service_core::internal::config::identity::{ldap, openid, tls};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct IamMetricsHandle {
    pub(super) revocation_records: Option<usize>,
    pub(super) last_refresh: u64,
    pub(super) last_duration_ms: u64,
    pub(super) refresh_successes: u64,
    pub(super) refresh_failures: u64,
    pub(super) scrape_policy: Option<ScrapePolicy>,
}

pub(super) struct ScrapePolicy {
    pub(super) allow: bool,
    pub(super) checks: Arc<parking_lot::Mutex<Vec<policy::Args>>>,
}

s3lite_service_core::impl_hub_any!(IamMetricsHandle);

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

#[async_trait::async_trait]
impl CredentialLookup for IamMetricsHandle {
    async fn check_key(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, bool)> {
        panic!("a metrics read must not call check_key");
    }

    async fn get_user(&self, _ctx: &Ctx, _access_key: &str) -> (UserIdentity, bool) {
        panic!("a metrics read must not call get_user");
    }

    fn identity_record(&self, _access_key: &str) -> Result<(UserIdentity, bool)> {
        panic!("a metrics read must not call identity_record");
    }

    fn is_temp_user(&self, _name: &str) -> Result<(bool, String)> {
        panic!("a metrics read must not call is_temp_user");
    }

    fn is_service_account(&self, _name: &str) -> Result<(bool, String)> {
        panic!("a metrics read must not call is_service_account");
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for IamMetricsHandle {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        panic!("a metrics read must not call notify_for_user");
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        panic!("a metrics read must not call notify_for_service_account");
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        panic!("a metrics read must not call notify_for_group");
    }
}

#[async_trait::async_trait]
impl PolicyAdministration for IamMetricsHandle {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        panic!("a metrics read must not call set_policy");
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        panic!("a metrics read must not call delete_policy");
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        panic!("a metrics read must not call info_policy");
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        panic!("a metrics read must not call list_policies");
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        panic!("a metrics read must not call current_policies");
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for IamMetricsHandle {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        panic!("a metrics read must not call policy_db_set");
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        panic!("a metrics read must not call policy_db_get");
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("a metrics read must not call policy_db_update_builtin");
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("a metrics read must not call policy_db_update_ldap");
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        panic!("a metrics read must not call get_combined_policy");
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for IamMetricsHandle {
    async fn query_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("a metrics read must not call query_policy_entities");
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("a metrics read must not call list_bucket_users");
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        panic!("a metrics read must not call get_role_policy");
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        panic!("a metrics read must not call iam_policy_claim_name_open_id");
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        panic!("a metrics read must not call get_users_sys_type");
    }
}

#[async_trait::async_trait]
impl LdapDirectory for IamMetricsHandle {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("a metrics read must not call list_ldap_users");
    }

    async fn query_ldap_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("a metrics read must not call query_ldap_policy_entities");
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        panic!("a metrics read must not call normalize_ldap_access_keypairs");
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        panic!("a metrics read must not call normalize_ldap_mapping_import");
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for IamMetricsHandle {
    async fn get_service_account_identity(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("a metrics read must not call get_service_account_identity");
    }

    async fn get_temp_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("a metrics read must not call get_temp_account");
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        panic!("a metrics read must not call list_policy_docs");
    }
}

#[async_trait::async_trait]
impl IamPeerReload for IamMetricsHandle {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        panic!("a metrics read must not call load_policy");
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Result<()> {
        panic!("a metrics read must not call load_policy_mapping");
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        panic!("a metrics read must not call load_user_by_access_key");
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("a metrics read must not call load_user_after_delete");
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("a metrics read must not call load_service_account");
    }
}

#[async_trait::async_trait]
impl IamGroupReload for IamMetricsHandle {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        panic!("a metrics read must not call load_group");
    }
}

impl IdentityProviderSettings for IamMetricsHandle {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        panic!("a metrics read must not call ldap_config");
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        panic!("a metrics read must not call open_id_config");
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        panic!("a metrics read must not call sts_tls_config");
    }
}
