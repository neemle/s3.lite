//! The configured topology and site identity read by the replication workers.
use crate::admin_types;
use crate::cmd::*;
use crate::pkg::policy;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

pub(in crate::cmd) struct SiteTopology {
    pub(in crate::cmd) deployment_id: String,
    pub(in crate::cmd) info: admin_types::SiteReplicationInfo,
}

#[test]
fn the_site_reports_when_its_replication_signing_key_has_not_been_loaded() {
    use crate::cmd::iam_directory_tests::TestDirectory;

    let app = AppState::new();
    app.iam.iam_sys.svc_set(Some(Arc::new(TestDirectory::default())));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteTopology {
        deployment_id: "west".into(),
        info: admin_types::SiteReplicationInfo { enabled: true, ..Default::default() },
    })));
    let error = extract_jwt_claims(&AuthCtx::of(&app), &UserIdentity::default()).err().unwrap();
    assert!(s3lite_errkit::has(&error, &TokenKeyError::SigningKeyUnavailable));
}

#[test]
fn a_replicated_iam_session_uses_the_cached_signing_key_of_the_site() {
    use crate::internal::auth;

    let app = AppState::new();
    *app.iam.active_cred.write() = auth::Credentials {
        access_key: "root-storage".into(),
        secret_key: "root-storage-test-key".into(),
        ..Default::default()
    };
    let auth = AuthCtx::of(&app);
    assert_eq!(get_token_signing_key(&auth).unwrap(), "root-storage-test-key");

    let site_key = "replication-test-signing-key";
    app.repl.site_replicator_cred.set(site_key);
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteTopology {
        deployment_id: "west".into(),
        info: admin_types::SiteReplicationInfo {
            enabled: true,
            name: "west".into(),
            ..Default::default()
        },
    })));
    assert_eq!(get_token_signing_key(&auth).unwrap(), site_key);

    let access_key = "replicated-session";
    let token = auth::jwt_sign_with_access_key(access_key, &mut serde_json::Map::new(), site_key);
    let identity = UserIdentity {
        credentials: auth::Credentials {
            access_key: access_key.into(),
            secret_key: "session-access-secret".into(),
            session_token: token,
            ..Default::default()
        },
        ..Default::default()
    };
    let claims = extract_jwt_claims(&auth, &identity).unwrap();
    assert_eq!(claims.lookup("accessKey"), (access_key.to_owned(), true));
    assert_eq!(token_secret(&auth, &identity.credentials).unwrap(), site_key);
}

s3lite_host_ports::impl_hub_any!(SiteTopology);

#[async_trait::async_trait]
impl SiteReplicationState for SiteTopology {
    fn is_enabled(&self) -> bool {
        self.info.enabled
    }

    fn site_name(&self) -> String {
        self.info.name.clone()
    }

    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> {
        Ok(self.info.clone())
    }

    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) {
        unreachable!("the topology fixture does not provide get_peer_for_upload")
    }

    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> {
        unreachable!("the topology fixture does not provide get_depl_id_for_endpoint")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHooks for SiteTopology {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> {
        unreachable!("the topology fixture does not provide iam_change_hook")
    }

    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> {
        unreachable!("the topology fixture does not provide bucket_meta_hook")
    }

    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> {
        unreachable!("the topology fixture does not provide make_bucket_hook")
    }

    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> {
        unreachable!("the topology fixture does not provide delete_bucket_hook")
    }
}

#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteTopology {
    async fn add_peer_clusters(
        &self,
        _replication: &ReplState,
        _psites: Vec<admin_types::PeerSite>,
        _options: admin_types::SRAddOptions,
    ) -> Result<admin_types::ReplicateAddStatus> {
        unreachable!("the topology fixture does not provide add_peer_clusters")
    }

    async fn edit_peer_cluster(
        &self,
        _replication: &ReplState,
        _peer: admin_types::PeerInfo,
        _options: admin_types::SREditOptions,
    ) -> Result<admin_types::ReplicateEditStatus> {
        unreachable!("the topology fixture does not provide edit_peer_cluster")
    }

    async fn remove_peer_cluster(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<admin_types::ReplicateRemoveStatus> {
        unreachable!("the topology fixture does not provide remove_peer_cluster")
    }

    async fn site_replication_status(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRStatusInfo> {
        unreachable!("the topology fixture does not provide site_replication_status")
    }
}

#[async_trait::async_trait]
impl SiteResyncControl for SiteTopology {
    async fn start_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        unreachable!("the topology fixture does not provide start_resync")
    }

    async fn cancel_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> {
        unreachable!("the topology fixture does not provide cancel_resync")
    }
}

#[async_trait::async_trait]
impl SiteReplicationHealing for SiteTopology {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        unreachable!("the topology fixture does not provide heal_buckets")
    }

    async fn heal_with_leadership(
        &self,
        _replication: &ReplState,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _schedule: HealSchedule,
    ) {
        unreachable!("the topology fixture does not provide heal_with_leadership")
    }

    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> {
        unreachable!("the topology fixture does not provide heal_iam_deletions")
    }
}

#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteTopology {
    async fn peer_add_policy_handler(
        &self,
        _policy_name: &str,
        _new_policy: Option<policy::Policy>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_add_policy_handler")
    }

    async fn peer_iam_user_change_handler(
        &self,
        _change: Option<admin_types::SRIAMUser>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_iam_user_change_handler")
    }

    async fn peer_group_info_change_handler(
        &self,
        _change: Option<admin_types::SRGroupInfo>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_group_info_change_handler")
    }

    async fn peer_svc_acc_change_handler(
        &self,
        _change: Option<admin_types::SRSvcAccChange>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_svc_acc_change_handler")
    }

    async fn peer_policy_mapping_handler(
        &self,
        _mapping: Option<admin_types::SRPolicyMapping>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_policy_mapping_handler")
    }
}

#[async_trait::async_trait]
impl SitePeerCredentialHandlers for SiteTopology {
    async fn peer_sts_acc_handler(
        &self,
        _sts_cred: Option<admin_types::SRSTSCredential>,
        _updated_at: Timestamp,
    ) -> Result<()> {
        unreachable!("the topology fixture does not provide peer_sts_acc_handler")
    }

    async fn replication_item(&self, _ctx: &Ctx, _item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) {
        unreachable!("the topology fixture does not provide replication_item")
    }
}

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
