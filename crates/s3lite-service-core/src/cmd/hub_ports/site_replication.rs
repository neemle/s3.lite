//! Narrow ports of the site replication system (DOS-103): what the write paths, the admin API, the peers and the healer ask of it.
#![warn(unused_must_use)]
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use crate::cmd::iam_types::{IamReplicationItem, IamRevisionMetrics};
use crate::cmd::lowered::netperf;
use crate::cmd::site_client::SiteClient;
use crate::cmd::site_replication_types::{HealSchedule, SrDeps, SrPeerInfo, SrState, get_site_client};
use s3lite_host_ports::hub_any::HubAny;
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

/// Is this deployment part of a replicated site group, and who are the sites.
#[async_trait::async_trait]
pub trait SiteReplicationState: Send + Sync {
    fn is_enabled(&self) -> bool;
    fn site_name(&self) -> String;
    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo>;
    async fn get_peer_for_upload(&self, deployment_id: &str) -> (SrPeerInfo, bool);
    fn get_depl_id_for_endpoint(&self, endpoint: &str) -> Result<String>;
}

/// The hooks the write paths call after a local change so it is forwarded to the peer sites.
#[async_trait::async_trait]
pub trait SiteReplicationHooks: Send + Sync {
    async fn iam_change_hook(&self, mut item: admin_types::SRIAMItem) -> Result<()>;
    async fn bucket_meta_hook(&self, item: admin_types::SRBucketMeta) -> Result<()>;
    async fn make_bucket_hook(&self, bucket: &str, mut options: MakeBucketOptions) -> Result<()>;
    async fn delete_bucket_hook(&self, bucket: &str, force_delete: bool) -> Result<()>;
}

/// The admin API of site replication: group membership and status.
#[async_trait::async_trait]
pub trait SiteReplicationAdministration: Send + Sync {
    async fn add_peer_clusters(&self, replication: &ReplState, psites: Vec<admin_types::PeerSite>, options: admin_types::SRAddOptions) -> Result<admin_types::ReplicateAddStatus>;
    async fn edit_peer_cluster(&self, replication: &ReplState, peer: admin_types::PeerInfo, options: admin_types::SREditOptions) -> Result<admin_types::ReplicateEditStatus>;
    async fn remove_peer_cluster(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<admin_types::ReplicateRemoveStatus>;
    async fn site_replication_status(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRStatusInfo>;
}

/// Start or cancel the resync of a peer site.
#[async_trait::async_trait]
pub trait SiteResyncControl: Send + Sync {
    async fn start_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus>;
    async fn cancel_resync(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, peer: admin_types::PeerInfo) -> Result<admin_types::SRResyncOpStatus>;
}

/// Convergence passes: buckets, deletions and the leader-elected heal loop.
#[async_trait::async_trait]
pub trait SiteReplicationHealing: Send + Sync {
    async fn heal_buckets(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()>;
    async fn heal_with_leadership(&self, replication: &ReplState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, schedule: HealSchedule);
    async fn heal_iam_deletions(&self, ctx: &Ctx) -> Result<()>;
}

/// What a peer site pushes at this node: IAM entities to apply.
#[async_trait::async_trait]
pub trait SitePeerIamHandlers: Send + Sync {
    async fn peer_add_policy_handler(&self, policy_name: &str, new_policy: Option<policy::Policy>, updated_at: Timestamp) -> Result<()>;
    async fn peer_iam_user_change_handler(&self, change: Option<admin_types::SRIAMUser>, updated_at: Timestamp) -> Result<()>;
    async fn peer_group_info_change_handler(&self, change: Option<admin_types::SRGroupInfo>, updated_at: Timestamp) -> Result<()>;
    async fn peer_svc_acc_change_handler(&self, change: Option<admin_types::SRSvcAccChange>, updated_at: Timestamp) -> Result<()>;
    async fn peer_policy_mapping_handler(&self, mapping: Option<admin_types::SRPolicyMapping>, updated_at: Timestamp) -> Result<()>;
}

/// Temporary credentials and replication items pushed by a peer site.
#[async_trait::async_trait]
pub trait SitePeerCredentialHandlers: Send + Sync {
    async fn peer_sts_acc_handler(&self, sts_cred: Option<admin_types::SRSTSCredential>, updated_at: Timestamp) -> Result<()>;
    async fn replication_item(&self, ctx: &Ctx, item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>);
}

/// Metrics and internal state of site replication.
#[async_trait::async_trait]
pub trait SiteReplicationDiagnostics: Send + Sync {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary>;
    fn state_snapshot(&self) -> (SrState, bool);
    fn log_peer_failure(&self, dst_peer: &str, annotation: &str, failure: anyhow::Error);
    fn deployment_id(&self) -> String;
    async fn get_site_client(&self, deployment_id: &str) -> Result<SiteClient>;
}

/// The dependencies the composition root hands to the site replication system.
pub trait SiteReplicationWiring: Send + Sync {
    fn set_deps(&self, deps: SrDeps);
}

/// The membership operations a peer site invokes over the site RPC (join, edit, remove, state, meta info).
#[async_trait::async_trait]
pub trait SitePeerRpcOperations: Send + Sync {
    async fn peer_join_req(&self, replication: &ReplState, arg: admin_types::SRPeerJoinReq) -> Result<()>;
    async fn peer_edit_req(&self, arg: admin_types::PeerInfo) -> Result<()>;
    async fn internal_remove_req(&self, replication: &ReplState, object_api: &Arc<dyn ObjectLayer>, rreq: admin_types::SRRemoveReq) -> Result<()>;
    async fn peer_state_edit_req(&self, arg: admin_types::SRStateEditReq) -> Result<()>;
    async fn site_replication_meta_info(&self, replication: &ReplState, obj_api: &Arc<dyn ObjectLayer>, options: admin_types::SRStatusOptions) -> Result<admin_types::SRInfo>;
}

/// The replication operations a peer site invokes over the site RPC (IAM items, bucket ops, bucket items, IdP settings).
#[async_trait::async_trait]
pub trait SitePeerReplicationOperations: Send + Sync {
    async fn peer_replicate_iam_item(&self, item: admin_types::SRIAMItem) -> Result<()>;
    async fn peer_bucket_op(&self, object_api: &Arc<dyn ObjectLayer>, request: &pb::BucketOpRequest) -> Result<()>;
    async fn peer_replicate_bucket_item(&self, item: admin_types::SRBucketMeta) -> Result<()>;
    async fn get_idp_settings(&self) -> admin_types::IDPSettings;
}

/// The counters of the IAM revision healer (metrics).
pub trait SiteIamRevisionMetrics: Send + Sync {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics;
}

/// Loading the persisted configuration (start-up and the peer reload signal) and the site network test.
#[async_trait::async_trait]
pub trait SiteReplicationStartup: Send + Sync {
    /// Load the site replication configuration from the object layer.
    async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()>;
    /// Network test between the sites.
    async fn netperf(&self, duration: Duration) -> Result<admin_types::SiteNetPerfResult>;
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait SiteReplicationHandle: HubAny + SiteReplicationStartup + SiteIamRevisionMetrics + SiteReplicationState + SiteReplicationHooks + SiteReplicationAdministration + SiteResyncControl + SiteReplicationHealing + SitePeerIamHandlers + SitePeerCredentialHandlers + SiteReplicationDiagnostics + SiteReplicationWiring + SitePeerRpcOperations + SitePeerReplicationOperations + Send + Sync {}

impl<T: HubAny + SiteReplicationStartup + SiteIamRevisionMetrics + SiteReplicationState + SiteReplicationHooks + SiteReplicationAdministration + SiteResyncControl + SiteReplicationHealing + SitePeerIamHandlers + SitePeerCredentialHandlers + SiteReplicationDiagnostics + SiteReplicationWiring + SitePeerRpcOperations + SitePeerReplicationOperations + Send + Sync> SiteReplicationHandle for T {}
