use super::*;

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

