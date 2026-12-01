use anyhow::{Result, anyhow};
use parking_lot::RwLock;
use s3lite_admin_types as admin_types;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::*;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{AppState, IamRevisionProtocol};
use s3lite_service_core::internal::config::identity::{ldap, openid, tls};
use s3lite_sitepb::pb::IamRevisionsReply;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::{
    IAMUserType, MappedPolicy, NewServiceAccountOpts, PolicyDoc, UpdateServiceAccountOpts, UserIdentity, UsersSysType,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::BatchJobPrincipal;
use crate::PeerError;
use crate::batch_policy_port::{BatchPolicySnapshotHandle, IamBatchPolicies, IamBatchSlots};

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
    fn unused(&self) -> ! {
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

#[async_trait::async_trait]
impl PolicyAssignment for TestIam {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        self.unused()
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        self.unused()
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.unused()
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        self.unused()
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for TestIam {
    async fn query_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        self.unused()
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.unused()
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        self.unused()
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        self.unused()
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        self.unused()
    }
}

#[async_trait::async_trait]
impl LdapDirectory for TestIam {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        self.unused()
    }

    async fn query_ldap_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        self.unused()
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        self.unused()
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamPeerReload for TestIam {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        self.unused()
    }

    async fn load_policy_mapping(&self, _ctx: &Ctx, _user_or_group: &str, _user_type: IAMUserType, _is_group: bool) -> Result<()> {
        self.unused()
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        self.unused()
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        self.unused()
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamGroupReload for TestIam {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for TestIam {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        self.unused()
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        self.unused()
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        self.unused()
    }
}

impl IdentityProviderSettings for TestIam {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        self.unused()
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        self.unused()
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        self.unused()
    }
}

impl IamRevocationRecords for TestIam {
    fn revocation_record_count(&self) -> Option<usize> {
        self.unused()
    }
}

impl IamRefreshStatistics for TestIam {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        self.unused()
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        self.unused()
    }

    fn total_refresh_successes(&self) -> u64 {
        self.unused()
    }

    fn total_refresh_failures(&self) -> u64 {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for TestIam {
    async fn get_service_account_identity(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        self.unused()
    }

    async fn get_temp_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        self.unused()
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        self.unused()
    }
}

#[async_trait::async_trait]
impl IamRevisionProtocol for TestIam {
    async fn peer_iam_revisions(&self, _app: &'static AppState, _ctx: &Ctx, _batch_json: &[u8]) -> Result<IamRevisionsReply> {
        self.unused()
    }
}

// The batch policy port: the two policies a job principal is decided with, and whether the store could answer at all.
#[derive(Default)]
pub(crate) struct TestBatchPolicies {
    pub(crate) mapped: Option<policy::Policy>,
    pub(crate) session: Option<policy::Policy>,
    pub(crate) failure: Option<String>,
    pub(crate) asked: RwLock<Vec<(String, bool, bool)>>,
    pub(crate) asked_versions: RwLock<Vec<(String, Option<Vec<String>>)>>,
}

// The snapshot of the store the authorization holds across one decision.
pub(crate) struct TestSnapshot;

impl BatchPolicySnapshotHandle for TestSnapshot {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[async_trait::async_trait]
impl IamBatchPolicies for TestBatchPolicies {
    async fn batch_snapshot(&self, _ctx: &Ctx) -> Box<dyn BatchPolicySnapshotHandle> {
        Box::new(TestSnapshot)
    }

    async fn batch_local_policies(
        &self,
        _principal: &BatchJobPrincipal,
        args: &policy::Args,
        with_mapped: bool,
        snapshot: Option<&dyn BatchPolicySnapshotHandle>,
    ) -> Result<(Option<policy::Policy>, Option<policy::Policy>)> {
        self.asked.write().push((args.action.to_string(), with_mapped, snapshot.is_some()));
        self.asked_versions.write().push((args.action.to_string(), args.condition_values.get("versionid").cloned()));
        if let Some(text) = &self.failure {
            return Err(anyhow!("{text}"));
        }
        Ok((self.mapped.clone(), self.session.clone()))
    }
}

// A process state whose IAM has loaded and answers for the submitter, with the batch policy port installed. The state
// outlives the test: the slots it installs are read through `AuthCtx<'static>`.
pub(crate) fn state_with_batch_authz(iam: TestIam, policies: TestBatchPolicies) -> &'static AppState {
    state_with_policies(iam, Arc::new(policies))
}

// The same, with the policy port kept shared so a test can read what the authorization asked it.
pub(crate) fn state_with_policies(iam: TestIam, policies: Arc<TestBatchPolicies>) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.iam.iam_sys.svc_set(Some(Arc::new(iam)));
    app.iam.install_batch_policies(policies);
    app
}
