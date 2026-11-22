//! The answers of the hub while it is not configured (a deployment without it, a bare test state).
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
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
    async fn get_peer_for_upload(&self, deployment_id: &str) -> (SrPeerInfo, bool) {
        (Default::default(), false)
    }
    fn get_depl_id_for_endpoint(&self, endpoint: &str) -> Result<String> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for DisabledSiteReplication {
    async fn iam_change_hook(&self, mut item: admin_types::SRIAMItem) -> Result<()> {
        Ok(())
    }
    async fn bucket_meta_hook(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        Ok(())
    }
    async fn make_bucket_hook(&self, bucket: &str, mut options: MakeBucketOptions) -> Result<()> {
        Ok(())
    }
    async fn delete_bucket_hook(&self, bucket: &str, force_delete: bool) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for DisabledSiteReplication {
    async fn add_peer_clusters(&self, replication: &ReplState, psites: Vec<admin_types::PeerSite>, options: admin_types::SRAddOptions) -> Result<admin_types::ReplicateAddStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn edit_peer_cluster(&self, replication: &ReplState, peer: admin_types::PeerInfo, options: admin_types::SREditOptions) -> Result<admin_types::ReplicateEditStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn remove_peer_cluster(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<admin_types::ReplicateRemoveStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRStatusInfo> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for DisabledSiteReplication {
    async fn start_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
    async fn cancel_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for DisabledSiteReplication {
    async fn heal_buckets(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        Ok(())
    }
    async fn heal_with_leadership(&self, replication: &ReplState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, schedule: HealSchedule) {}
    async fn heal_iam_deletions(&self, ctx: &Ctx) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for DisabledSiteReplication {
    async fn peer_add_policy_handler(&self, policy_name: &str, new_policy: Option<policy::Policy>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_iam_user_change_handler(&self, change: Option<admin_types::SRIAMUser>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_group_info_change_handler(&self, change: Option<admin_types::SRGroupInfo>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_svc_acc_change_handler(&self, change: Option<admin_types::SRSvcAccChange>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn peer_policy_mapping_handler(&self, mapping: Option<admin_types::SRPolicyMapping>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for DisabledSiteReplication {
    async fn peer_sts_acc_handler(&self, sts_cred: Option<admin_types::SRSTSCredential>, updated_at: Timestamp) -> Result<()> {
        Ok(())
    }
    async fn replication_item(&self, ctx: &Ctx, item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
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
    fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {}
    fn deployment_id(&self) -> String {
        String::new()
    }
    async fn get_site_client(&self, deployment_id: &str) -> Result<SiteClient> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

impl SiteReplicationWiring for DisabledSiteReplication {
    fn set_deps(&self, deps: SrDeps) {}
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for DisabledSiteReplication {
    async fn peer_join_req(&self, replication: &ReplState, arg: admin_types::SRPeerJoinReq) -> Result<()> {
        Ok(())
    }
    async fn peer_edit_req(&self, arg: admin_types::PeerInfo) -> Result<()> {
        Ok(())
    }
    async fn internal_remove_req(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<()> {
        Ok(())
    }
    async fn peer_state_edit_req(&self, arg: admin_types::SRStateEditReq) -> Result<()> {
        Ok(())
    }
    async fn site_replication_meta_info(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        Err(anyhow::anyhow!("site replication is not configured"))
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for DisabledSiteReplication {
    async fn peer_replicate_iam_item(&self, item: admin_types::SRIAMItem) -> Result<()> {
        Ok(())
    }
    async fn peer_bucket_op(&self, object_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()> {
        Ok(())
    }
    async fn peer_replicate_bucket_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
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
