use crate::*;
use crate::prelude::*;
use parking_lot::Mutex as PLMutex;
use parking_lot::RwLock as PLRwLock;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::tls as xtls;
use std::sync::atomic::AtomicU64;
use tokio_util::sync::CancellationToken;
use crate::internal::{arn, auth};
use crate::internal::config::identity::openid;
use s3lite_types::reloc::iam::{
    NewServiceAccountOpts,
    UpdateServiceAccountOpts, UsersSysType,
};
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_time::Timestamp;
use crate::admin_types;
use std::collections::HashMap;
use std::time::Duration;

// IAMSys - config system.
// NOTE: Go mutates these fields through a pointer under the embedded sync.Mutex; the mutable ones
// are wrapped in parking_lot locks here for interior mutability.
pub struct IAMSys {
    // Need to keep them here to keep alignment - ref: https://golang.org/pkg/sync/atomic/#pkg-note-BUG
    // metrics
    pub last_refresh_time_unix_nano: AtomicU64,
    pub last_refresh_duration_milliseconds: AtomicU64,
    pub total_refresh_successes: AtomicU64,
    pub total_refresh_failures: AtomicU64,

    pub mutex: PLMutex<()>, // sync.Mutex

    pub iam_refresh_interval: PLRwLock<Duration>,

    pub ldap_config: PLRwLock<xldap::Config>,     // only valid if usersSysType is LDAPUsers
    pub open_id_config: PLRwLock<openid::Config>,  // only valid if OpenID is configured
    pub ststls_config: PLRwLock<xtls::Config>,    // only valid if STS TLS is configured

    pub users_sys_type: PLRwLock<UsersSysType>,

    pub roles_map: PLRwLock<HashMap<arn::ARN, String>>,

    // Persistence layer for IAM subsystem
    pub store: PLRwLock<Option<Arc<IAMStoreSys>>>,

    // configLoaded will be closed and remain so after first load.
    pub config_loaded: CancellationToken,

    // what the IAM system reads besides its own store: active credentials, site region, server config, KMS.
    pub auth: AuthCtx<'static>,
}

#[async_trait::async_trait]
impl UserAdministration for IAMSys {
    async fn create_user(&self, ctx: &Ctx, access_key: &str, user_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp> {
        IAMSys::create_user(self, ctx, access_key, user_request).await
    }
    async fn delete_user(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        IAMSys::delete_user(self, ctx, access_key, notify_peers).await
    }
    async fn set_user_status(&self, ctx: &Ctx, access_key: &str, status: admin_types::AccountStatus) -> Result<Timestamp> {
        IAMSys::set_user_status(self, ctx, access_key, status).await
    }
    async fn get_user_info(&self, ctx: &Ctx, name: &str) -> Result<admin_types::UserInfo> {
        IAMSys::get_user_info(self, ctx, name).await
    }
    async fn list_users(&self, ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        IAMSys::list_users(self, ctx).await
    }
}

#[async_trait::async_trait]
impl ServiceAccountAdministration for IAMSys {
    async fn new_service_account(&self, ctx: &Ctx, parent_user: &str, groups: Vec<String>, options: NewServiceAccountOpts) -> Result<(auth::Credentials, Timestamp)> {
        IAMSys::new_service_account(self, ctx, parent_user, groups, options).await
    }
    async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        IAMSys::update_service_account(self, ctx, access_key, options).await
    }
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        IAMSys::delete_service_account(self, ctx, access_key, notify_peers).await
    }
    async fn get_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        IAMSys::get_service_account(self, ctx, access_key).await
    }
    async fn list_service_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        IAMSys::list_service_accounts(self, ctx, access_key).await
    }
}

#[async_trait::async_trait]
impl TemporaryCredentials for IAMSys {
    async fn set_temp_user(&self, ctx: &Ctx, access_key: &str, cred: auth::Credentials, policy_name: &str) -> Result<Timestamp> {
        IAMSys::set_temp_user(self, ctx, access_key, cred, policy_name).await
    }
    async fn get_temporary_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        IAMSys::get_temporary_account(self, ctx, access_key).await
    }
    async fn list_sts_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        IAMSys::list_sts_accounts(self, ctx, access_key).await
    }
    async fn revoke_tokens(&self, ctx: &Ctx, access_key: &str, token_revoke_type: &str) -> Result<()> {
        IAMSys::revoke_tokens(self, ctx, access_key, token_revoke_type).await
    }
    async fn list_all_access_keys(&self, ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        IAMSys::list_all_access_keys(self, ctx).await
    }
}

#[async_trait::async_trait]
impl GroupAdministration for IAMSys {
    async fn add_users_to_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> Result<Timestamp> {
        IAMSys::add_users_to_group(self, ctx, group, members).await
    }
    async fn remove_users_from_group(&self, ctx: &Ctx, group: &str, members: Vec<String>) -> (Timestamp, Result<()>) {
        IAMSys::remove_users_from_group(self, ctx, group, members).await
    }
    async fn set_group_status(&self, ctx: &Ctx, group: &str, enabled: bool) -> Result<Timestamp> {
        IAMSys::set_group_status(self, ctx, group, enabled).await
    }
    async fn get_group_description(&self, group: &str) -> Result<admin_types::GroupDesc> {
        IAMSys::get_group_description(self, group).await
    }
    async fn list_groups(&self, ctx: &Ctx) -> Result<Vec<String>> {
        IAMSys::list_groups(self, ctx).await
    }
}

#[async_trait::async_trait]
impl IamLifecycle for IAMSys {
    fn initialized(&self) -> bool {
        IAMSys::initialized(self)
    }
    fn ready_for_decisions(&self) -> bool {
        IAMSys::ready_for_decisions(self)
    }
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, etcd_client: Option<Arc<EtcdClient>>, iam_refresh_interval: Duration) {
        IAMSys::initialize(&self, ctx, obj_api, etcd_client, iam_refresh_interval).await
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for IAMSys {
    async fn is_allowed(&self, args: policy::Args) -> bool {
        IAMSys::is_allowed(self, args).await
    }
    async fn does_policy_allow(&self, policy: &str, args: policy::Args) -> bool {
        IAMSys::does_policy_allow(self, policy, args).await
    }
    async fn policy_sets_for_explicit_deny(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        IAMSys::policy_sets_for_explicit_deny(self, cred).await
    }
    async fn unread_tag_policy_sets(&self, cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        IAMSys::unread_tag_policy_sets(self, cred).await
    }
}

#[async_trait::async_trait]
impl CredentialLookup for IAMSys {
    async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        IAMSys::check_key(self, ctx, access_key).await
    }
    async fn get_user(&self, ctx: &Ctx, access_key: &str) -> (UserIdentity, bool) {
        IAMSys::get_user(self, ctx, access_key).await
    }
    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        IAMSys::identity_record(self, access_key)
    }
    fn is_temp_user(&self, name: &str) -> Result<(bool, String)> {
        IAMSys::is_temp_user(self, name)
    }
    fn is_service_account(&self, name: &str) -> Result<(bool, String)> {
        IAMSys::is_service_account(self, name)
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for IAMSys {
    async fn notify_for_user(&self, ctx: &Ctx, access_key: &str, is_temp: bool) {
        IAMSys::notify_for_user(self, ctx, access_key, is_temp).await
    }
    async fn notify_for_service_account(&self, ctx: &Ctx, access_key: &str) {
        IAMSys::notify_for_service_account(self, ctx, access_key).await
    }
    async fn notify_for_group(&self, ctx: &Ctx, group: &str) {
        IAMSys::notify_for_group(self, ctx, group).await
    }
}

#[async_trait::async_trait]
impl PolicyAdministration for IAMSys {
    async fn set_policy(&self, ctx: &Ctx, policy_name: &str, new_policy: policy::Policy) -> Result<Timestamp> {
        IAMSys::set_policy(self, ctx, policy_name, new_policy).await
    }
    async fn delete_policy(&self, ctx: &Ctx, policy_name: &str, notify_peers: bool) -> Result<()> {
        IAMSys::delete_policy(self, ctx, policy_name, notify_peers).await
    }
    fn info_policy(&self, policy_name: &str) -> Result<admin_types::PolicyInfo> {
        IAMSys::info_policy(self, policy_name)
    }
    async fn list_policies(&self, ctx: &Ctx, bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        IAMSys::list_policies(self, ctx, bucket_name).await
    }
    async fn current_policies(&self, policy_name: &str) -> Result<String> {
        IAMSys::current_policies(self, policy_name).await
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for IAMSys {
    async fn policy_db_set(&self, ctx: &Ctx, key: MappedPolicyKey<'_>, policy: &str) -> Result<Timestamp> {
        IAMSys::policy_db_set(self, ctx, key, policy).await
    }
    async fn policy_db_get(&self, name: &str, groups: &[String]) -> Result<Vec<String>> {
        IAMSys::policy_db_get(self, name, groups).await
    }
    async fn policy_db_update_builtin(&self, ctx: &Ctx, is_attach: bool, request: admin_types::PolicyAssociationReq) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        IAMSys::policy_db_update_builtin(self, ctx, is_attach, request).await
    }
    async fn policy_db_update_ldap(&self, ctx: &Ctx, is_attach: bool, request: admin_types::PolicyAssociationReq) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        IAMSys::policy_db_update_ldap(self, ctx, is_attach, request).await
    }
    async fn get_combined_policy(&self, policies: &[String]) -> Result<policy::Policy> {
        IAMSys::get_combined_policy(self, policies).await
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for IAMSys {
    async fn query_policy_entities(&self, ctx: &Ctx, query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        IAMSys::query_policy_entities(self, ctx, query).await
    }
    async fn list_bucket_users(&self, ctx: &Ctx, bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        IAMSys::list_bucket_users(self, ctx, bucket).await
    }
    fn get_role_policy(&self, arn_str: &str) -> Result<(arn::ARN, String)> {
        IAMSys::get_role_policy(self, arn_str)
    }
    fn iam_policy_claim_name_open_id(&self) -> String {
        IAMSys::iam_policy_claim_name_open_id(self)
    }
    fn get_users_sys_type(&self) -> UsersSysType {
        IAMSys::get_users_sys_type(self)
    }
}
