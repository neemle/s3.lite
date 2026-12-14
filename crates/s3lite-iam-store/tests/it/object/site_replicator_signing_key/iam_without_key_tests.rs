use super::site_group_member_tests::NOT_ASKED;
use async_trait::async_trait;
use s3lite_iam_store::{
    IamRevisionMetrics, SiteIamRevisionMetrics, SitePeerReplicationOperations, SiteReplicationStartup, admin_types,
};
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, IamSecretKeys, PolicyAdministration, PolicyAssignment, RequestAuthorizer,
    ServiceAccountAdministration, TemporaryCredentials, UserAdministration,
};
use s3lite_types::reloc::iam::{IAMUserType, NewServiceAccountOpts, UpdateServiceAccountOpts, UserIdentity};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_iam_store::domain::policy;
use s3lite_iam_store::internal::auth;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use super::site_group_member_tests::{ReplicatorKeyUnavailable, SiteGroupMember};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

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
pub(super) struct IamWithoutReplicatorKey;

s3lite_service_core::impl_hub_any!(IamWithoutReplicatorKey);

pub(super) const NOT_READ: &str = "the store reads the replicator secret key and nothing else from the IAM service";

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
