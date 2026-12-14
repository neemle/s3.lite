use s3lite_iam_store::AppState;
use super::iam_without_key_tests::NOT_READ;
use async_trait::async_trait;
use s3lite_iam_store::{IamRevisionProtocol, admin_types};
use s3lite_ports::hubs::iam::{
    IamChangeNotifier, IamGroupReload, IamLifecycle, IamPeerReload, IamRecordSnapshots, IamRefreshStatistics,
    IamRevocationRecords, IdentityProviderSettings, LdapDirectory, PolicyEntityQueries,
};
use s3lite_types::reloc::iam::{IAMUserType, MappedPolicy, PolicyDoc, UserIdentity, UsersSysType, new_user_identity};
use anyhow::Result;
use crate::object::admin_endpoints::temporary_credentials;
use crate::object::{object_store_sys, objects_in_app};
use super::iam_without_key_tests::IamWithoutReplicatorKey;
use parking_lot::RwLock;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_iam_store::domain::policy;
use s3lite_iam_store::internal::config::identity::{ldap, openid, tls};
use s3lite_kernel::domain::kernel::arn;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_sitepb::pb;
use super::site_group_member_tests::{ReplicatorKeyUnavailable, SiteGroupMember};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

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
pub(super) fn site_group_state() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteGroupMember)));
    app.iam.iam_sys.svc_set(Some(Arc::new(IamWithoutReplicatorKey)));
    app
}

#[tokio::test]
pub(super) async fn revoking_tokens_fails_when_the_site_replicator_key_cannot_be_read() {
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
pub(super) async fn listing_access_keys_fails_when_the_site_replicator_key_cannot_be_read() {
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
