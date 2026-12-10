use super::*;

#[async_trait::async_trait]
impl SiteReplicationDiagnostics for SiteTopology {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> {
        unreachable!("the topology fixture does not provide get_site_metrics")
    }

    fn state_snapshot(&self) -> (SrState, bool) {
        (
            SrState {
                name: self.info.name.clone(),
                peers: self
                    .info
                    .sites
                    .iter()
                    .map(|peer| (peer.deployment_id.clone(), peer.clone()))
                    .collect(),
                ..Default::default()
            },
            self.info.enabled,
        )
    }

    fn log_peer_failure(&self, _dst_peer: &str, _annotation: &str, _failure: anyhow::Error) {
        unreachable!("the topology fixture does not provide log_peer_failure")
    }

    fn deployment_id(&self) -> String {
        self.deployment_id.clone()
    }

    async fn get_site_client(&self, deployment_id: &str) -> Result<SiteClient> {
        Err(anyhow::anyhow!(
            "site replication client unavailable for {deployment_id}"
        ))
    }
}

impl SiteReplicationWiring for SiteTopology {
    fn set_deps(&self, _deps: SrDeps) {
        unreachable!("the topology fixture does not provide set_deps")
    }
}

#[async_trait::async_trait]
impl SitePeerRpcOperations for SiteTopology {
    async fn peer_join_req(&self, _replication: &ReplState, _arg: admin_types::SRPeerJoinReq) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_join_req")
    }

    async fn peer_edit_req(&self, _arg: admin_types::PeerInfo) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_edit_req")
    }

    async fn internal_remove_req(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide internal_remove_req")
    }

    async fn peer_state_edit_req(&self, _arg: admin_types::SRStateEditReq) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_state_edit_req")
    }

    async fn site_replication_meta_info(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRInfo> {
        unreachable!("the topology fixture does not provide site_replication_meta_info")
    }
}

#[async_trait::async_trait]
impl SitePeerReplicationOperations for SiteTopology {
    async fn peer_replicate_iam_item(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_replicate_iam_item")
    }

    async fn peer_bucket_op(&self, _object_api: &Arc<dyn ObjectLayer>, _request: &pb::BucketOpRequest) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_bucket_op")
    }

    async fn peer_replicate_bucket_item(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_replicate_bucket_item")
    }

    async fn get_idp_settings(&self) -> admin_types::IDPSettings {
        unreachable!("the topology fixture does not provide get_idp_settings")
    }
}

impl SiteIamRevisionMetrics for SiteTopology {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics {
        unreachable!("the topology fixture does not provide iam_revision_metrics")
    }
}

#[async_trait::async_trait]
impl SiteReplicationStartup for SiteTopology {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        unreachable!("the topology fixture does not provide initialize")
    }

    async fn netperf(&self, _duration: Duration) -> Result<admin_types::SiteNetPerfResult> {
        unreachable!("the topology fixture does not provide netperf")
    }
}
