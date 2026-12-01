//! A directory double for the core callers of IAM. Unexpected calls fail so tests exercise the intended port.
use crate::cmd::{AppState, IamError, IamRevisionProtocol};
use crate::internal::config::identity::{ldap, openid, tls};
use anyhow::Result;
use parking_lot::{Mutex, RwLock};
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct TestDirectory {
    pub(super) initialized: bool,
    pub(super) lookup_unavailable: bool,
    pub(super) users: HashMap<String, UserIdentity>,
    pub(super) users_sys_type: UsersSysType,
    pub(super) allowed: Option<policy::Action>,
    pub(super) decisions: Mutex<Vec<policy::Args>>,
    pub(super) batches: Mutex<Vec<Vec<u8>>>,
    pub(super) ldap: RwLock<ldap::Config>,
    pub(super) open_id: RwLock<openid::Config>,
    pub(super) tls: RwLock<tls::Config>,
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

#[async_trait::async_trait]
impl PolicyAdministration for TestDirectory {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(set_policy))
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(delete_policy))
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        panic!("unexpected IAM call to {}", stringify!(info_policy))
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        panic!("unexpected IAM call to {}", stringify!(list_policies))
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        panic!("unexpected IAM call to {}", stringify!(current_policies))
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for TestDirectory {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_set))
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_get))
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_update_builtin))
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        panic!("unexpected IAM call to {}", stringify!(policy_db_update_ldap))
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        panic!("unexpected IAM call to {}", stringify!(get_combined_policy))
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for TestDirectory {
    async fn query_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("unexpected IAM call to {}", stringify!(query_policy_entities))
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("unexpected IAM call to {}", stringify!(list_bucket_users))
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        panic!("unexpected IAM call to {}", stringify!(get_role_policy))
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        panic!("unexpected IAM call to {}", stringify!(iam_policy_claim_name_open_id))
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        self.users_sys_type.clone()
    }
}

#[async_trait::async_trait]
impl LdapDirectory for TestDirectory {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        panic!("unexpected IAM call to {}", stringify!(list_ldap_users))
    }

    async fn query_ldap_policy_entities(
        &self,
        _ctx: &Ctx,
        _query: admin_types::PolicyEntitiesQuery,
    ) -> Result<admin_types::PolicyEntitiesResult> {
        panic!("unexpected IAM call to {}", stringify!(query_ldap_policy_entities))
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        panic!("unexpected IAM call to {}", stringify!(normalize_ldap_access_keypairs))
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        panic!("unexpected IAM call to {}", stringify!(normalize_ldap_mapping_import))
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for TestDirectory {
    async fn get_service_account_identity(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_service_account_identity))
    }

    async fn get_temp_account(
        &self,
        _ctx: &Ctx,
        _access_key: &str,
    ) -> Result<(UserIdentity, Option<s3lite_policy::domain::policy::Policy>)> {
        panic!("unexpected IAM call to {}", stringify!(get_temp_account))
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        panic!("unexpected IAM call to {}", stringify!(list_policy_docs))
    }
}

#[async_trait::async_trait]
impl IamPeerReload for TestDirectory {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_policy))
    }

    async fn load_policy_mapping(
        &self,
        _ctx: &Ctx,
        _user_or_group: &str,
        _user_type: IAMUserType,
        _is_group: bool,
    ) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_policy_mapping))
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_user_by_access_key))
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_user_after_delete))
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_service_account))
    }
}

#[async_trait::async_trait]
impl IamGroupReload for TestDirectory {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        panic!("unexpected IAM call to {}", stringify!(load_group))
    }
}

impl IdentityProviderSettings for TestDirectory {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        &self.ldap
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        &self.open_id
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        &self.tls
    }
}

impl IamRevocationRecords for TestDirectory {
    fn revocation_record_count(&self) -> Option<usize> {
        panic!("unexpected IAM call to {}", stringify!(revocation_record_count))
    }
}

impl IamRefreshStatistics for TestDirectory {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(last_refresh_time_unix_nano))
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        panic!(
            "unexpected IAM call to {}",
            stringify!(last_refresh_duration_milliseconds)
        )
    }

    fn total_refresh_successes(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(total_refresh_successes))
    }

    fn total_refresh_failures(&self) -> u64 {
        panic!("unexpected IAM call to {}", stringify!(total_refresh_failures))
    }
}
