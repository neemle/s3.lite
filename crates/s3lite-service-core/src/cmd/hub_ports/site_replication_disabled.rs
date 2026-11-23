//! The answers of the hub while it is not configured (a deployment without it, a bare test state).
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use crate::cmd::hub_ports::site_replication::{
    SiteIamRevisionMetrics, SitePeerCredentialHandlers, SitePeerIamHandlers,
    SitePeerReplicationOperations, SitePeerRpcOperations, SiteReplicationAdministration,
    SiteReplicationDiagnostics, SiteReplicationHealing, SiteReplicationHooks,
    SiteReplicationStartup, SiteReplicationState, SiteReplicationWiring, SiteResyncControl,
};
use crate::cmd::iam_types::{IamReplicationItem, IamRevisionMetrics};
use crate::cmd::lowered::netperf;
use crate::cmd::site_client::SiteClient;
use crate::cmd::site_replication_types::{HealSchedule, SrDeps, SrPeerInfo, SrState, get_site_client};
use s3lite_ports::cmd::object_api_interface::MakeBucketOptions;
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use std::time::Duration;
use s3lite_time::Timestamp;
use s3lite_sitepb::pb;

/// Site replication is not configured.
#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledSiteReplication;

#[async_trait::async_trait]
impl SiteReplicationState for DisabledSiteReplication {
    fn is_enabled(&self) -> bool {
        false
    }
    fn site_name(&self) -> String {
        String::new()
    }
    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) {
        (Default::default(), false)
    }
    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for DisabledSiteReplication {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        Ok(())
    }
    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        Ok(())
    }
    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        Ok(())
    }
    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for DisabledSiteReplication {
    async fn add_peer_clusters(&self, _replication: &ReplState, _psites: Vec<admin_types::PeerSite>, _options: admin_types::SRAddOptions) -> Result<admin_types::ReplicateAddStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn edit_peer_cluster(&self, _replication: &ReplState, _peer: admin_types::PeerInfo, _options: admin_types::SREditOptions) -> Result<admin_types::ReplicateEditStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn remove_peer_cluster(&self, _replication: &ReplState, _object_api: &Arc<dyn ObjectLayer>, _rreq: admin_types::SRRemoveReq) -> Result<admin_types::ReplicateRemoveStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn site_replication_status(&self, _replication: &ReplState, _obj_api: &Arc<dyn ObjectLayer>, _options: admin_types::SRStatusOptions) -> Result<admin_types::SRStatusInfo> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for DisabledSiteReplication {
    async fn start_resync(&self, _replication: &ReplState, _obj_api: &Arc<dyn ObjectLayer>, _peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn cancel_resync(&self, _replication: &ReplState, _obj_api: &Arc<dyn ObjectLayer>, _peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for DisabledSiteReplication {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        Ok(())
    }
    async fn heal_with_leadership(&self, _replication: &ReplState, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>, _schedule: HealSchedule) {}
    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for DisabledSiteReplication {
    async fn peer_add_policy_handler(&self, _policy_name: &str, _new_policy: Option<policy::Policy>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_iam_user_change_handler(&self, _change: Option<admin_types::SRIAMUser>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_group_info_change_handler(&self, _change: Option<admin_types::SRGroupInfo>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_svc_acc_change_handler(&self, _change: Option<admin_types::SRSvcAccChange>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_policy_mapping_handler(&self, _mapping: Option<admin_types::SRPolicyMapping>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for DisabledSiteReplication {
    async fn peer_sts_acc_handler(&self, _sts_cred: Option<admin_types::SRSTSCredential>, _updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn replication_item(&self, _ctx: &Ctx, _item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        (Default::default(), Ok(()))
    }
}

#[async_trait::async_trait]
impl SiteReplicationDiagnostics for DisabledSiteReplication {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    fn state_snapshot(&self) -> (SrState, bool) {
        (Default::default(), false)
    }
    fn log_peer_failure(&self, _dst_peer: &str, _annotation: &str, _failure: anyhow::Error) {}
    fn deployment_id(&self) -> String {
        String::new()
    }
    async fn get_site_client(&self, _deployment_id: &str) -> Result<SiteClient> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

impl SiteReplicationWiring for DisabledSiteReplication {
    fn set_deps(&self, _deps: SrDeps) {}
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for DisabledSiteReplication {
    async fn peer_join_req(&self, _replication: &ReplState, _arg: admin_types::SRPeerJoinReq) -> Result<()> {
        Ok(())
    }
    async fn peer_edit_req(&self, _arg: admin_types::PeerInfo) -> Result<()> {
        Ok(())
    }
    async fn internal_remove_req(&self, _replication: &ReplState, _object_api: &Arc<dyn ObjectLayer>, _rreq: admin_types::SRRemoveReq) -> Result<()> {
        Ok(())
    }
    async fn peer_state_edit_req(&self, _arg: admin_types::SRStateEditReq) -> Result<()> {
        Ok(())
    }
    async fn site_replication_meta_info(&self, _replication: &ReplState, _obj_api: &Arc<dyn ObjectLayer>, _options: admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for DisabledSiteReplication {
    async fn peer_replicate_iam_item(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        Ok(())
    }
    async fn peer_bucket_op(&self, _object_api: &Arc<dyn ObjectLayer>, _request: &pb::BucketOpRequest) -> Result<()> {
        Ok(())
    }
    async fn peer_replicate_bucket_item(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        Ok(())
    }
    async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        Default::default()
    }
}

impl SiteIamRevisionMetrics for DisabledSiteReplication {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics {
        static NONE: std::sync::LazyLock<IamRevisionMetrics> = std::sync::LazyLock::new(Default::default);
        &NONE
    }
}

#[async_trait::async_trait]
impl SiteReplicationStartup for DisabledSiteReplication {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        Ok(())
    }
    async fn netperf(&self, _duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}
