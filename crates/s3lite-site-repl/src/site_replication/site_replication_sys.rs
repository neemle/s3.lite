use crate::prelude::Result;
use crate::{
    HealSchedule, IamReplicationItem, IamRevisionMetrics, IamRevisionProgress,
    MakeBucketOptions, ObjectLayer, ReplState, SiteClient, SiteIamRevisionMetrics,
    SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations,
    SitePeerRpcOperations, SiteReplicationAdministration, SiteReplicationDiagnostics,
    SiteReplicationHealing, SiteReplicationHooks, SiteReplicationStartup, SiteReplicationState,
    SiteReplicationWiring, SiteResyncControl, SrPeerInfo, SrState, admin_types,
};
use s3lite_service_core::cmd::SrDeps;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use parking_lot::{Mutex, RwLock};
use crate::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_sitepb::pb;
use crate::site_replication::sr_iam_cache::SrIAMCache;

/// SiteReplicationSys - manages cluster-level replication.
#[derive(Default)]
pub struct SiteReplicationSys {
    // embedded sync.RWMutex
    pub rw_mutex: RwLock<()>,
    pub resync_mu: Mutex<()>, // serialize site resync configuration start/cancel

    pub enabled: RwLock<bool>,

    // In-memory and persisted multi-site replication state.
    pub state: RwLock<SrState>,

    pub iam_meta_cache: RwLock<SrIAMCache>,
    pub heal_once: parking_lot::Once, // Configuration reloads must not spawn more healing loops.
    pub iam_heal_mu: tokio::sync::Mutex<()>,
    pub iam_revision_progress: Mutex<HashMap<String, IamRevisionProgress>>,
    pub iam_revision_metrics: IamRevisionMetrics,
    /// The other contexts of the process this system reads (bound by `wire`, else on first use to the process state).
    pub deps: std::sync::OnceLock<SrDeps>,
}

#[async_trait::async_trait]
impl SiteReplicationState for SiteReplicationSys {
    fn is_enabled(&self) -> bool {
        SiteReplicationSys::is_enabled(self)
    }
    fn site_name(&self) -> String {
        SiteReplicationSys::site_name(self)
    }
    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        SiteReplicationSys::get_cluster_info(self).await
    }
    async fn get_peer_for_upload(&self, deployment_id: &str) -> (SrPeerInfo, bool) {
        SiteReplicationSys::get_peer_for_upload(self, deployment_id).await
    }
    fn get_depl_id_for_endpoint(&self, endpoint: &str) -> Result<String> {
        SiteReplicationSys::get_depl_id_for_endpoint(self, endpoint)
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for SiteReplicationSys {
    async fn iam_change_hook(&self, item: admin_types::SRIAMItem) -> Result<()> {
        SiteReplicationSys::iam_change_hook(self, item).await
    }
    async fn bucket_meta_hook(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        SiteReplicationSys::bucket_meta_hook(self, item).await
    }
    async fn make_bucket_hook(&self, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        SiteReplicationSys::make_bucket_hook(self, bucket, options).await
    }
    async fn delete_bucket_hook(&self, bucket: &str, force_delete: bool) -> Result<()> {
        SiteReplicationSys::delete_bucket_hook(self, bucket, force_delete).await
    }
    async fn bucket_delete_scope(&self) -> Result<String> {
        SiteReplicationSys::bucket_delete_scope(self).await
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteReplicationSys {
    async fn add_peer_clusters(&self, replication: &ReplState, psites: Vec<admin_types::PeerSite>, options: admin_types::SRAddOptions) -> Result<admin_types::ReplicateAddStatus> {
        SiteReplicationSys::add_peer_clusters(self, replication, psites, options).await
    }
    async fn edit_peer_cluster(&self, replication: &ReplState, peer: admin_types::PeerInfo, options: admin_types::SREditOptions) -> Result<admin_types::ReplicateEditStatus> {
        SiteReplicationSys::edit_peer_cluster(self, replication, peer, options).await
    }
    async fn remove_peer_cluster(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<admin_types::ReplicateRemoveStatus> {
        SiteReplicationSys::remove_peer_cluster(self, replication, object_api, rreq).await
    }
    async fn site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRStatusInfo> {
        SiteReplicationSys::site_replication_status(self, replication, obj_api, options).await
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for SiteReplicationSys {
    async fn start_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        SiteReplicationSys::start_resync(self, replication, obj_api, peer).await
    }
    async fn cancel_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus> {
        SiteReplicationSys::cancel_resync(self, replication, obj_api, peer).await
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for SiteReplicationSys {
    async fn heal_buckets(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        SiteReplicationSys::heal_buckets(self, obj_api).await
    }
    async fn heal_with_leadership(&self, replication: &ReplState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, schedule: HealSchedule) {
        SiteReplicationSys::heal_with_leadership(self, replication, ctx, obj_api, schedule).await
    }
    async fn heal_iam_deletions(&self, ctx: &Ctx) -> Result<()> {
        SiteReplicationSys::heal_iam_deletions(self, ctx).await
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteReplicationSys {
    async fn peer_add_policy_handler(&self, policy_name: &str, new_policy: Option<policy::Policy>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_add_policy_handler(self, policy_name, new_policy, updated_at).await
    }
    async fn peer_iam_user_change_handler(&self, change: Option<admin_types::SRIAMUser>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_iam_user_change_handler(self, change, updated_at).await
    }
    async fn peer_group_info_change_handler(&self, change: Option<admin_types::SRGroupInfo>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_group_info_change_handler(self, change, updated_at).await
    }
    async fn peer_svc_acc_change_handler(&self, change: Option<admin_types::SRSvcAccChange>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_svc_acc_change_handler(self, change, updated_at).await
    }
    async fn peer_policy_mapping_handler(&self, mapping: Option<admin_types::SRPolicyMapping>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_policy_mapping_handler(self, mapping, updated_at).await
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for SiteReplicationSys {
    async fn peer_sts_acc_handler(&self, sts_cred: Option<admin_types::SRSTSCredential>, updated_at: Timestamp) -> Result<()> {
        SiteReplicationSys::peer_sts_acc_handler(self, sts_cred, updated_at).await
    }
    async fn replication_item(&self, ctx: &Ctx, item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        SiteReplicationSys::replication_item(self, ctx, item).await
    }
}

#[async_trait::async_trait]
impl SiteReplicationDiagnostics for SiteReplicationSys {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        SiteReplicationSys::get_site_metrics(self).await
    }
    fn state_snapshot(&self) -> (SrState, bool) {
        SiteReplicationSys::state_snapshot(self)
    }
    fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error) {
        SiteReplicationSys::log_peer_failure(self, dst_peer, annotation, failure)
    }
    fn deployment_id(&self) -> String {
        SiteReplicationSys::deployment_id(self)
    }
    async fn get_site_client(&self, deployment_id: &str) -> Result<SiteClient> {
        SiteReplicationSys::get_site_client(self, deployment_id).await
    }
}

impl SiteReplicationWiring for SiteReplicationSys {
    fn set_deps(&self, deps: SrDeps) {
        SiteReplicationSys::set_deps(self, deps)
    }
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for SiteReplicationSys {
    async fn peer_join_req(&self, replication: &ReplState, arg: admin_types::SRPeerJoinReq) -> Result<()> {
        SiteReplicationSys::peer_join_req(self, replication, arg).await
    }
    async fn peer_edit_req(&self, arg: admin_types::PeerInfo) -> Result<()> {
        SiteReplicationSys::peer_edit_req(self, arg).await
    }
    async fn internal_remove_req(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<()> {
        SiteReplicationSys::internal_remove_req(self, replication, object_api, rreq).await
    }
    async fn peer_state_edit_req(&self, arg: admin_types::SRStateEditReq) -> Result<()> {
        SiteReplicationSys::peer_state_edit_req(self, arg).await
    }
    async fn site_replication_meta_info(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRInfo> {
        SiteReplicationSys::site_replication_meta_info(self, replication, obj_api, options).await
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for SiteReplicationSys {
    async fn peer_replicate_iam_item(&self, item: admin_types::SRIAMItem) -> Result<()> {
        SiteReplicationSys::peer_replicate_iam_item(self, item).await
    }
    async fn peer_bucket_op(&self, object_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()> {
        SiteReplicationSys::peer_bucket_op(self, object_api, request).await
    }
    async fn peer_replicate_bucket_item(&self, item: admin_types::SRBucketMeta) -> Result<()> {
        SiteReplicationSys::peer_replicate_bucket_item(self, item).await
    }
    async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        SiteReplicationSys::get_idp_settings(self).await
    }
}

impl SiteIamRevisionMetrics for SiteReplicationSys {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics {
        &self.iam_revision_metrics
    }
}

#[async_trait::async_trait]
impl SiteReplicationStartup for SiteReplicationSys {
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        SiteReplicationSys::initialize(self, ctx, obj_api).await
    }
    async fn netperf(&self, duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        SiteReplicationSys::netperf(self, duration).await
    }
}
