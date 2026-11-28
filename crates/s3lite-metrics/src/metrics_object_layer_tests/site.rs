use crate::{
    AppState, HealSchedule, IamReplicationItem, IamRevisionMetrics, ReplState, SiteClient, SiteIamRevisionMetrics,
    SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations, SitePeerRpcOperations,
    SiteReplicationAdministration, SiteReplicationDiagnostics, SiteReplicationHealing, SiteReplicationHooks,
    SiteReplicationStartup, SiteReplicationState, SiteReplicationWiring, SiteResyncControl, SrDeps, SrPeerInfo,
    SrState, admin_types, pkg::policy,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_ports::{cmd::object_api_interface::MakeBucketOptions, ports::object::ObjectLayer};
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::{sync::Arc, time::Duration};

struct SiteReport;

s3lite_service_core::impl_hub_any!(SiteReport);

#[async_trait::async_trait]
impl SiteReplicationState for SiteReport {
    fn is_enabled(&self) -> bool {
        true
    }

    fn site_name(&self) -> String {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for SiteReport {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteReport {
    async fn add_peer_clusters(
        &self,
        _replication: &ReplState,
        _psites: Vec<admin_types::PeerSite>,
        _options: admin_types::SRAddOptions,
    ) -> Result<admin_types::ReplicateAddStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn edit_peer_cluster(
        &self,
        _replication: &ReplState,
        _peer: admin_types::PeerInfo,
        _options: admin_types::SREditOptions,
    ) -> Result<admin_types::ReplicateEditStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn remove_peer_cluster(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<admin_types::ReplicateRemoveStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn site_replication_status(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRStatusInfo> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for SiteReport {
    async fn start_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn cancel_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for SiteReport {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn heal_with_leadership(
        &self,
        _replication: &ReplState,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _schedule: HealSchedule,
    ) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteReport {
    async fn peer_add_policy_handler(
        &self,
        _policy_name: &str,
        _new_policy: Option<policy::Policy>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_iam_user_change_handler(
        &self,
        _change: Option<admin_types::SRIAMUser>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_group_info_change_handler(
        &self,
        _change: Option<admin_types::SRGroupInfo>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_svc_acc_change_handler(
        &self,
        _change: Option<admin_types::SRSvcAccChange>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_policy_mapping_handler(
        &self,
        _mapping: Option<admin_types::SRPolicyMapping>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for SiteReport {
    async fn peer_sts_acc_handler(
        &self,
        _sts_cred: Option<admin_types::SRSTSCredential>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn replication_item(&self, _ctx: &Ctx, _item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationDiagnostics for SiteReport {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        Ok(admin_types::SRMetricsSummary {
            replica_size: 2048,
            replica_count: 2,
            ..Default::default()
        })
    }

    fn state_snapshot(&self) -> (SrState, bool) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    fn log_peer_failure(&self, _dst_peer: &str, _annotation: &str, _failure: anyhow::Error) {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    fn deployment_id(&self) -> String {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_site_client(&self, _deployment_id: &str) -> Result<SiteClient> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

impl SiteReplicationWiring for SiteReport {
    fn set_deps(&self, _deps: SrDeps) {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for SiteReport {
    async fn peer_join_req(&self, _replication: &ReplState, _arg: admin_types::SRPeerJoinReq) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_edit_req(&self, _arg: admin_types::PeerInfo) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn internal_remove_req(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_state_edit_req(&self, _arg: admin_types::SRStateEditReq) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn site_replication_meta_info(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRInfo> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for SiteReport {
    async fn peer_replicate_iam_item(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_bucket_op(&self, _object_api: &Arc<dyn ObjectLayer>, _request: &pb::BucketOpRequest) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn peer_replicate_bucket_item(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

impl SiteIamRevisionMetrics for SiteReport {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

#[async_trait::async_trait]
impl SiteReplicationStartup for SiteReport {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected site replication operation during a metrics scrape")
    }

    async fn netperf(&self, _duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        panic!("unexpected site replication operation during a metrics scrape")
    }
}

pub(super) fn enable_site_replication(app: &AppState) {
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteReport)));
}
