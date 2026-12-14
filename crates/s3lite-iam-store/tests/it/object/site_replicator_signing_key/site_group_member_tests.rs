use async_trait::async_trait;
use s3lite_iam_store::{
    HealSchedule, IamReplicationItem, SiteClient, SitePeerCredentialHandlers, SitePeerIamHandlers,
    SitePeerRpcOperations, SiteReplicationAdministration, SiteReplicationDiagnostics, SiteReplicationHealing,
    SiteReplicationHooks, SiteReplicationState, SiteReplicationWiring, SiteResyncControl, SrDeps, SrPeerInfo, SrState,
    admin_types,
};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_service_core::cmd::ReplState;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_iam_store::domain::policy;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use std::sync::Arc;

// The signing key of a session token when the node belongs to a replicated site group: the store
// takes it from the site replicator credential, so a credential that cannot be read fails the
// operation instead of signing and verifying tokens with the local root credential.

/// The IAM service cannot read the secret key of the site replicator service account.
#[derive(Debug, PartialEq)]
pub(super) struct ReplicatorKeyUnavailable;

impl std::fmt::Display for ReplicatorKeyUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("the secret key of the site replicator account cannot be read")
    }
}

impl std::error::Error for ReplicatorKeyUnavailable {}

/// A member of a replicated site group. Only the answer to "is it enabled" matters here: every
/// other call would be a bug in the test, so it stops instead of answering with a plausible value.
#[derive(Default)]
pub(super) struct SiteGroupMember;

s3lite_service_core::impl_hub_any!(SiteGroupMember);

pub(super) const NOT_ASKED: &str = "the IAM store reads only whether site replication is enabled";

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
