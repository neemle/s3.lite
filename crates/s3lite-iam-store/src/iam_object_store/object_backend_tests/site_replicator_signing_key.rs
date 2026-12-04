use super::*;
use super::admin_endpoints::temporary_credentials;
use anyhow::Result;
use crate::internal::auth;
use crate::internal::config::identity::{ldap, openid, tls};
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use s3lite_sitepb::pb;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_time::Timestamp;
use crate::domain::policy;
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc, time::Duration};

// The signing key of a session token when the node belongs to a replicated site group: the store
// takes it from the site replicator credential, so a credential that cannot be read fails the
// operation instead of signing and verifying tokens with the local root credential.

/// The IAM service cannot read the secret key of the site replicator service account.
#[derive(Debug, PartialEq)]
struct ReplicatorKeyUnavailable;

impl std::fmt::Display for ReplicatorKeyUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("the secret key of the site replicator account cannot be read")
    }
}

impl std::error::Error for ReplicatorKeyUnavailable {}

/// A member of a replicated site group. Only the answer to "is it enabled" matters here: every
/// other call would be a bug in the test, so it stops instead of answering with a plausible value.
#[derive(Default)]
struct SiteGroupMember;

s3lite_service_core::impl_hub_any!(SiteGroupMember);

const NOT_ASKED: &str = "the IAM store reads only whether site replication is enabled";

#[async_trait::async_trait]
impl SiteReplicationState for SiteGroupMember {
    fn is_enabled(&self) -> bool {
        true
    }

    fn site_name(&self) -> String {
        unimplemented!("{NOT_ASKED}")
    }

    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) {
        unimplemented!("{NOT_ASKED}")
    }

    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for SiteGroupMember {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteGroupMember {
    async fn add_peer_clusters(
        &self,
        _replication: &ReplState,
        _psites: Vec<admin_types::PeerSite>,
        _options: admin_types::SRAddOptions,
    ) -> Result<admin_types::ReplicateAddStatus> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn edit_peer_cluster(
        &self,
        _replication: &ReplState,
        _peer: admin_types::PeerInfo,
        _options: admin_types::SREditOptions,
    ) -> Result<admin_types::ReplicateEditStatus> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn remove_peer_cluster(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<admin_types::ReplicateRemoveStatus> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn site_replication_status(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRStatusInfo> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for SiteGroupMember {
    async fn start_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn cancel_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for SiteGroupMember {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn heal_with_leadership(
        &self,
        _replication: &ReplState,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _schedule: HealSchedule,
    ) {
        unimplemented!("{NOT_ASKED}")
    }

    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteGroupMember {
    async fn peer_add_policy_handler(
        &self,
        _policy_name: &str,
        _new_policy: Option<policy::Policy>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_iam_user_change_handler(&self, _change: Option<admin_types::SRIAMUser>, _updated_at: Timestamp) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_group_info_change_handler(&self, _change: Option<admin_types::SRGroupInfo>, _updated_at: Timestamp) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_svc_acc_change_handler(&self, _change: Option<admin_types::SRSvcAccChange>, _updated_at: Timestamp) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_policy_mapping_handler(&self, _mapping: Option<admin_types::SRPolicyMapping>, _updated_at: Timestamp) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for SiteGroupMember {
    async fn peer_sts_acc_handler(&self, _sts_cred: Option<admin_types::SRSTSCredential>, _updated_at: Timestamp) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn replication_item(&self, _ctx: &Ctx, _item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteReplicationDiagnostics for SiteGroupMember {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        unimplemented!("{NOT_ASKED}")
    }

    fn state_snapshot(&self) -> (SrState, bool) {
        unimplemented!("{NOT_ASKED}")
    }

    fn log_peer_failure(&self, _dst_peer: &str, _annotation: &str, _failure: anyhow::Error) {
        unimplemented!("{NOT_ASKED}")
    }

    fn deployment_id(&self) -> String {
        unimplemented!("{NOT_ASKED}")
    }

    async fn get_site_client(&self, _deployment_id: &str) -> Result<SiteClient> {
        unimplemented!("{NOT_ASKED}")
    }
}

impl SiteReplicationWiring for SiteGroupMember {
    fn set_deps(&self, _deps: SrDeps) {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for SiteGroupMember {
    async fn peer_join_req(&self, _replication: &ReplState, _arg: admin_types::SRPeerJoinReq) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_edit_req(&self, _arg: admin_types::PeerInfo) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn internal_remove_req(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_state_edit_req(&self, _arg: admin_types::SRStateEditReq) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn site_replication_meta_info(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRInfo> {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for SiteGroupMember {
    async fn peer_replicate_iam_item(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_bucket_op(&self, _object_api: &Arc<dyn ObjectLayer>, _request: &pb::BucketOpRequest) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn peer_replicate_bucket_item(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        unimplemented!("{NOT_ASKED}")
    }
}

impl SiteIamRevisionMetrics for SiteGroupMember {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics {
        unimplemented!("{NOT_ASKED}")
    }
}

#[async_trait::async_trait]
impl SiteReplicationStartup for SiteGroupMember {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        unimplemented!("{NOT_ASKED}")
    }

    async fn netperf(&self, _duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        unimplemented!("{NOT_ASKED}")
    }
}

/// The IAM service of such a node, with no way to read the replicator account back: the store must
/// report that, not fall back to the credential of the node.
#[derive(Default)]
struct IamWithoutReplicatorKey;

s3lite_service_core::impl_hub_any!(IamWithoutReplicatorKey);

const NOT_READ: &str = "the store reads the replicator secret key and nothing else from the IAM service";

#[async_trait::async_trait]
impl IamSecretKeys for IamWithoutReplicatorKey {
    async fn load_secret_key(&self, _ctx: &Ctx, _user: &str, _user_type: IAMUserType) -> Result<String> {
        Err(anyhow::Error::new(ReplicatorKeyUnavailable))
    }
}

#[async_trait::async_trait]
impl RequestAuthorizer for IamWithoutReplicatorKey {
    async fn is_allowed(&self, _args: policy::Args) -> bool {
        unimplemented!("{NOT_READ}")
    }

    async fn does_policy_allow(&self, _policy: &str, _args: policy::Args) -> bool {
        unimplemented!("{NOT_READ}")
    }

    async fn policy_sets_for_explicit_deny(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        unimplemented!("{NOT_READ}")
    }

    async fn unread_tag_policy_sets(&self, _cred: &auth::Credentials) -> Vec<Vec<policy::Policy>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl CredentialLookup for IamWithoutReplicatorKey {
    async fn check_key(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, bool)> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_user(&self, _ctx: &Ctx, _access_key: &str) -> (UserIdentity, bool) {
        unimplemented!("{NOT_READ}")
    }

    fn identity_record(&self, _access_key: &str) -> Result<(UserIdentity, bool)> {
        unimplemented!("{NOT_READ}")
    }

    fn is_temp_user(&self, _name: &str) -> Result<(bool, String)> {
        unimplemented!("{NOT_READ}")
    }

    fn is_service_account(&self, _name: &str) -> Result<(bool, String)> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl UserAdministration for IamWithoutReplicatorKey {
    async fn create_user(&self, _ctx: &Ctx, _access_key: &str, _user_request: admin_types::AddOrUpdateUserReq) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn delete_user(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn set_user_status(&self, _ctx: &Ctx, _access_key: &str, _status: admin_types::AccountStatus) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_user_info(&self, _ctx: &Ctx, _name: &str) -> Result<admin_types::UserInfo> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl ServiceAccountAdministration for IamWithoutReplicatorKey {
    async fn new_service_account(
        &self,
        _ctx: &Ctx,
        _parent_user: &str,
        _groups: Vec<String>,
        _options: NewServiceAccountOpts,
    ) -> Result<(auth::Credentials, Timestamp)> {
        unimplemented!("{NOT_READ}")
    }

    async fn update_service_account(&self, _ctx: &Ctx, _access_key: &str, _options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn delete_service_account(&self, _ctx: &Ctx, _access_key: &str, _notify_peers: bool) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_service_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl TemporaryCredentials for IamWithoutReplicatorKey {
    async fn set_temp_user(&self, _ctx: &Ctx, _access_key: &str, _cred: auth::Credentials, _policy_name: &str) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_temporary_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_sts_accounts(&self, _ctx: &Ctx, _access_key: &str) -> Result<Vec<auth::Credentials>> {
        unimplemented!("{NOT_READ}")
    }

    async fn revoke_tokens(&self, _ctx: &Ctx, _access_key: &str, _token_revoke_type: &str) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_all_access_keys(&self, _ctx: &Ctx) -> Result<Vec<auth::Credentials>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl GroupAdministration for IamWithoutReplicatorKey {
    async fn add_users_to_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn remove_users_from_group(&self, _ctx: &Ctx, _group: &str, _members: Vec<String>) -> (Timestamp, Result<()>) {
        unimplemented!("{NOT_READ}")
    }

    async fn set_group_status(&self, _ctx: &Ctx, _group: &str, _enabled: bool) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_group_description(&self, _group: &str) -> Result<admin_types::GroupDesc> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_groups(&self, _ctx: &Ctx) -> Result<Vec<String>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl PolicyAdministration for IamWithoutReplicatorKey {
    async fn set_policy(&self, _ctx: &Ctx, _policy_name: &str, _new_policy: policy::Policy) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn delete_policy(&self, _ctx: &Ctx, _policy_name: &str, _notify_peers: bool) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    fn info_policy(&self, _policy_name: &str) -> Result<admin_types::PolicyInfo> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_policies(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, policy::Policy>> {
        unimplemented!("{NOT_READ}")
    }

    async fn current_policies(&self, _policy_name: &str) -> Result<String> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl PolicyAssignment for IamWithoutReplicatorKey {
    async fn policy_db_set(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _policy: &str) -> Result<Timestamp> {
        unimplemented!("{NOT_READ}")
    }

    async fn policy_db_get(&self, _name: &str, _groups: &[String]) -> Result<Vec<String>> {
        unimplemented!("{NOT_READ}")
    }

    async fn policy_db_update_builtin(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn policy_db_update_ldap(
        &self,
        _ctx: &Ctx,
        _is_attach: bool,
        _request: admin_types::PolicyAssociationReq,
    ) -> Result<(Timestamp, Vec<String>, Vec<String>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_combined_policy(&self, _policies: &[String]) -> Result<policy::Policy> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl PolicyEntityQueries for IamWithoutReplicatorKey {
    async fn query_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_bucket_users(&self, _ctx: &Ctx, _bucket: &str) -> Result<HashMap<String, admin_types::UserInfo>> {
        unimplemented!("{NOT_READ}")
    }

    fn get_role_policy(&self, _arn_str: &str) -> Result<(arn::ARN, String)> {
        unimplemented!("{NOT_READ}")
    }

    fn iam_policy_claim_name_open_id(&self) -> String {
        unimplemented!("{NOT_READ}")
    }

    fn get_users_sys_type(&self) -> UsersSysType {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl LdapDirectory for IamWithoutReplicatorKey {
    async fn list_ldap_users(&self, _ctx: &Ctx) -> Result<HashMap<String, admin_types::UserInfo>> {
        unimplemented!("{NOT_READ}")
    }

    async fn query_ldap_policy_entities(&self, _ctx: &Ctx, _query: admin_types::PolicyEntitiesQuery) -> Result<admin_types::PolicyEntitiesResult> {
        unimplemented!("{NOT_READ}")
    }

    async fn normalize_ldap_access_keypairs(
        &self,
        _ctx: &Ctx,
        _access_key_map: &mut HashMap<String, admin_types::SRSvcAccCreate>,
    ) -> (Vec<String>, Option<anyhow::Error>) {
        unimplemented!("{NOT_READ}")
    }

    async fn normalize_ldap_mapping_import(
        &self,
        _ctx: &Ctx,
        _is_group: bool,
        _policy_map: &mut HashMap<String, MappedPolicy>,
    ) -> Result<Vec<String>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamPeerReload for IamWithoutReplicatorKey {
    async fn load_policy(&self, _ctx: &Ctx, _policy_name: &str) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn load_policy_mapping(&self, _ctx: &Ctx, _user_or_group: &str, _user_type: IAMUserType, _is_group: bool) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn load_user_by_access_key(&self, _ctx: &Ctx, _access_key: &str, _user_type: IAMUserType) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn load_user_after_delete(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }

    async fn load_service_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamGroupReload for IamWithoutReplicatorKey {
    async fn load_group(&self, _ctx: &Ctx, _group: &str) -> Result<()> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamLifecycle for IamWithoutReplicatorKey {
    fn initialized(&self) -> bool {
        unimplemented!("{NOT_READ}")
    }

    fn ready_for_decisions(&self) -> bool {
        unimplemented!("{NOT_READ}")
    }

    async fn initialize(
        self: Arc<Self>,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _etcd_client: Option<Arc<EtcdClient>>,
        _iam_refresh_interval: Duration,
    ) {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamChangeNotifier for IamWithoutReplicatorKey {
    async fn notify_for_user(&self, _ctx: &Ctx, _access_key: &str, _is_temp: bool) {
        unimplemented!("{NOT_READ}")
    }

    async fn notify_for_service_account(&self, _ctx: &Ctx, _access_key: &str) {
        unimplemented!("{NOT_READ}")
    }

    async fn notify_for_group(&self, _ctx: &Ctx, _group: &str) {
        unimplemented!("{NOT_READ}")
    }
}

impl IdentityProviderSettings for IamWithoutReplicatorKey {
    fn ldap_config(&self) -> &RwLock<ldap::Config> {
        unimplemented!("{NOT_READ}")
    }

    fn open_id_config(&self) -> &RwLock<openid::Config> {
        unimplemented!("{NOT_READ}")
    }

    fn sts_tls_config(&self) -> &RwLock<tls::Config> {
        unimplemented!("{NOT_READ}")
    }
}

impl IamRefreshStatistics for IamWithoutReplicatorKey {
    fn last_refresh_time_unix_nano(&self) -> u64 {
        unimplemented!("{NOT_READ}")
    }

    fn last_refresh_duration_milliseconds(&self) -> u64 {
        unimplemented!("{NOT_READ}")
    }

    fn total_refresh_successes(&self) -> u64 {
        unimplemented!("{NOT_READ}")
    }

    fn total_refresh_failures(&self) -> u64 {
        unimplemented!("{NOT_READ}")
    }
}

impl IamRevocationRecords for IamWithoutReplicatorKey {
    fn revocation_record_count(&self) -> Option<usize> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamRecordSnapshots for IamWithoutReplicatorKey {
    async fn get_service_account_identity(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn get_temp_account(&self, _ctx: &Ctx, _access_key: &str) -> Result<(UserIdentity, Option<policy::Policy>)> {
        unimplemented!("{NOT_READ}")
    }

    async fn list_policy_docs(&self, _ctx: &Ctx, _bucket_name: &str) -> Result<HashMap<String, PolicyDoc>> {
        unimplemented!("{NOT_READ}")
    }
}

#[async_trait::async_trait]
impl IamRevisionProtocol for IamWithoutReplicatorKey {
    async fn peer_iam_revisions(&self, _app: &'static AppState, _ctx: &Ctx, _batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
        unimplemented!("{NOT_READ}")
    }
}

/// A node of a replicated site group whose IAM service cannot read the replicator account back.
fn site_group_state() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteGroupMember)));
    app.iam.iam_sys.svc_set(Some(Arc::new(IamWithoutReplicatorKey)));
    app
}

#[tokio::test]
async fn revoking_tokens_fails_when_the_site_replicator_key_cannot_be_read() {
    let (storage, _) = objects_in_app(site_group_state());
    let store = object_store_sys(storage);
    let ctx = Ctx::background();

    let (_, error) = store.revoke_tokens(&ctx, "boss", "").await;
    let error = error.expect("a revocation in a site group cannot run without the replicator key");

    assert!(
        s3lite_errkit::has(&error, &ReplicatorKeyUnavailable),
        "a revocation in a site group is signed with the replicator key, so it cannot run without it: {error:#}"
    );
}

#[tokio::test]
async fn listing_access_keys_fails_when_the_site_replicator_key_cannot_be_read() {
    let (storage, _) = objects_in_app(site_group_state());
    let store = object_store_sys(storage);
    let ctx = Ctx::background();
    {
        let mut cache = store.lock().await;
        let session = new_user_identity(temporary_credentials(store.auth, "session-key", "boss"));
        cache.iam_sts_accounts_map.insert("session-key".to_string(), session);
    }

    let error = store.list_access_keys(&ctx).await.unwrap_err();

    assert!(
        s3lite_errkit::has(&error, &ReplicatorKeyUnavailable),
        "the claims of a temporary account are read back with the replicator key, never with the local root one: {error:#}"
    );
}
