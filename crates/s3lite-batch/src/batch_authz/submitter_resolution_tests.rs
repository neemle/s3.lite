//! Who a batch job acts as: the credential recorded at submission, resolved again against the IAM state of every start.
#![warn(unused_must_use)]

use super::*;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz};
use crate::{AppState, BatchAuthzRequest, BatchJobSubmitterPtr, is_batch_job_authz_error, is_batch_job_unavailable, new_batch_job_submitter_with};
use crate::{IamRevisionMetrics, ObjectLayer, ReplState, SrDeps, admin_types};
use crate::pkg::policy;
use s3lite_service_core::cmd::*;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_sitepb::pb;
use std::time::Duration;
use crate::{SiteIamRevisionMetrics, SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations,
    SitePeerRpcOperations, SiteReplicationAdministration, SiteReplicationDiagnostics, SiteReplicationHealing,
    SiteReplicationHooks, SiteReplicationStartup, SiteReplicationState, SiteReplicationWiring, SiteResyncControl};
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use s3lite_time::Timestamp;
use std::sync::Arc;

const ROOT_KEY: &str = "root-account";
const ROOT_SECRET: &str = "root-secret";

// A process state whose IAM has loaded, holds one account, and answers for the batch policy port.
fn state_holding(access_key: &str, identity: UserIdentity) -> &'static AppState {
    let app = state_with_batch_authz(TestIam::holding(access_key, identity), TestBatchPolicies::default());
    let mut root = app.iam.active_cred.write();
    root.access_key = ROOT_KEY.to_string();
    root.secret_key = ROOT_SECRET.to_string();
    app
}

fn account(access_key: &str, secret: &str, parent_user: &str) -> auth::Credentials {
    auth::Credentials { access_key: access_key.to_string(), secret_key: secret.to_string(), parent_user: parent_user.to_string(), ..Default::default() }
}

fn record(cred: &auth::Credentials) -> UserIdentity {
    UserIdentity { credentials: cred.clone(), ..Default::default() }
}

// The submitter a StartBatchJob request bound to the credential it authenticated with.
fn bound(app: &'static AppState, cred: &auth::Credentials) -> BatchJobSubmitter {
    new_batch_job_submitter_with(&AuthCtx::of(app), cred).expect("an authenticated StartBatchJob request binds its credential to the job")
}

async fn resolve(app: &'static AppState, submitter: BatchJobSubmitter) -> Result<BatchJobPrincipal> {
    Some(submitter).principal(AuthCtx::of(app), &Ctx::background()).await
}

// The refusal a submitter record got. A principal carries no Debug: a resolved job here is the failure.
async fn refusal_of(app: &'static AppState, submitter: Option<BatchJobSubmitter>) -> Error {
    match submitter.principal(AuthCtx::of(app), &Ctx::background()).await {
        Ok(_) => panic!("the job resolved as a principal, but this record had to be refused"),
        Err(error) => error,
    }
}

// The reason a resolution refused, as the job records it.
fn reason(error: &Error) -> String {
    error.to_string()
}

// A session token as the identity service issues one: the claims of the account, signed HS256 with the secret
// `extract_jwt_claims` tries first (the credential's own secret key).
fn signed_session_token(claims: &str, secret: &str) -> String {
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let signing_input = format!("{}.{}", engine.encode(r#"{"alg":"HS256","typ":"JWT"}"#), engine.encode(claims));
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(secret.as_bytes()).expect("any length of secret");
    mac.update(signing_input.as_bytes());
    format!("{signing_input}.{}", engine.encode(mac.finalize().into_bytes()))
}

fn temp_account(session_token: &str) -> auth::Credentials {
    auth::Credentials {
        access_key: "session-key".to_string(),
        secret_key: "temp-secret".to_string(),
        parent_user: ROOT_KEY.to_string(),
        session_token: session_token.to_string(),
        expiration: Timestamp::from_secs_nanos(4_000_000_000, 0),
        ..Default::default()
    }
}

// The site replication handle of a deployment that has site replication turned on but
// answers nothing: a batch job only ever asks it for the key that signs session tokens.
struct SiteWithoutKey;

s3lite_service_core::impl_hub_any!(SiteWithoutKey);

#[async_trait::async_trait]
impl SiteReplicationState for SiteWithoutKey {
    fn is_enabled(&self) -> bool { true }
    fn site_name(&self) -> String { unreachable!("a batch job asks the site nothing: site_name") }
    async fn get_cluster_info(&self) -> Result<admin_types::SiteReplicationInfo> { unreachable!("a batch job asks the site nothing: get_cluster_info") }
    async fn get_peer_for_upload(&self, _deployment_id: &str) -> (SrPeerInfo, bool) { unreachable!("a batch job asks the site nothing: get_peer_for_upload") }
    fn get_depl_id_for_endpoint(&self, _endpoint: &str) -> Result<String> { unreachable!("a batch job asks the site nothing: get_depl_id_for_endpoint") }
}
#[async_trait::async_trait]
impl SiteReplicationHooks for SiteWithoutKey {
    async fn iam_change_hook(&self, _item: admin_types::SRIAMItem) -> Result<()> { unreachable!("a batch job asks the site nothing: iam_change_hook") }
    async fn bucket_meta_hook(&self, _item: admin_types::SRBucketMeta) -> Result<()> { unreachable!("a batch job asks the site nothing: bucket_meta_hook") }
    async fn make_bucket_hook(&self, _bucket: &str, _options: MakeBucketOptions) -> Result<()> { unreachable!("a batch job asks the site nothing: make_bucket_hook") }
    async fn delete_bucket_hook(&self, _bucket: &str, _force_delete: bool) -> Result<()> { unreachable!("a batch job asks the site nothing: delete_bucket_hook") }
}
#[async_trait::async_trait]
impl SiteReplicationAdministration for SiteWithoutKey {
    async fn add_peer_clusters(
        &self,
        _replication: &ReplState,
        _psites: Vec<admin_types::PeerSite>,
        _options: admin_types::SRAddOptions,
    ) -> Result<admin_types::ReplicateAddStatus> { unreachable!("a batch job asks the site nothing: add_peer_clusters") }
    async fn edit_peer_cluster(
        &self,
        _replication: &ReplState,
        _peer: admin_types::PeerInfo,
        _options: admin_types::SREditOptions,
    ) -> Result<admin_types::ReplicateEditStatus> { unreachable!("a batch job asks the site nothing: edit_peer_cluster") }
    async fn remove_peer_cluster(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<admin_types::ReplicateRemoveStatus> { unreachable!("a batch job asks the site nothing: remove_peer_cluster") }
    async fn site_replication_status(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRStatusInfo> { unreachable!("a batch job asks the site nothing: site_replication_status") }
}
#[async_trait::async_trait]
impl SiteResyncControl for SiteWithoutKey {
    async fn start_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> { unreachable!("a batch job asks the site nothing: start_resync") }
    async fn cancel_resync(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _peer: admin_types::PeerInfo,
    ) -> Result<admin_types::SRResyncOpStatus> { unreachable!("a batch job asks the site nothing: cancel_resync") }
}
#[async_trait::async_trait]
impl SiteReplicationHealing for SiteWithoutKey {
    async fn heal_buckets(&self, _obj_api: &Arc<dyn ObjectLayer>) -> Result<()> { unreachable!("a batch job asks the site nothing: heal_buckets") }
    async fn heal_with_leadership(
        &self,
        _replication: &ReplState,
        _ctx: &Ctx,
        _obj_api: Arc<dyn ObjectLayer>,
        _schedule: HealSchedule,
    ) { unreachable!("a batch job asks the site nothing: heal_with_leadership") }
    async fn heal_iam_deletions(&self, _ctx: &Ctx) -> Result<()> { unreachable!("a batch job asks the site nothing: heal_iam_deletions") }
}
#[async_trait::async_trait]
impl SitePeerIamHandlers for SiteWithoutKey {
    async fn peer_add_policy_handler(
        &self,
        _policy_name: &str,
        _new_policy: Option<policy::Policy>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_add_policy_handler") }
    async fn peer_iam_user_change_handler(
        &self,
        _change: Option<admin_types::SRIAMUser>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_iam_user_change_handler") }
    async fn peer_group_info_change_handler(
        &self,
        _change: Option<admin_types::SRGroupInfo>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_group_info_change_handler") }
    async fn peer_svc_acc_change_handler(
        &self,
        _change: Option<admin_types::SRSvcAccChange>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_svc_acc_change_handler") }
    async fn peer_policy_mapping_handler(
        &self,
        _mapping: Option<admin_types::SRPolicyMapping>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_policy_mapping_handler") }
}
#[async_trait::async_trait]
impl SitePeerCredentialHandlers for SiteWithoutKey {
    async fn peer_sts_acc_handler(
        &self,
        _sts_cred: Option<admin_types::SRSTSCredential>,
        _updated_at: Timestamp,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_sts_acc_handler") }
    async fn replication_item(&self, _ctx: &Ctx, _item: admin_types::SRIAMItem) -> (IamReplicationItem, Result<()>) { unreachable!("a batch job asks the site nothing: replication_item") }
}
#[async_trait::async_trait]
impl SiteReplicationDiagnostics for SiteWithoutKey {
    async fn get_site_metrics(&self) -> Result<admin_types::SRMetricsSummary> { unreachable!("a batch job asks the site nothing: get_site_metrics") }
    fn state_snapshot(&self) -> (SrState, bool) { unreachable!("a batch job asks the site nothing: state_snapshot") }
    fn log_peer_failure(&self, _dst_peer: &str, _annotation: &str, _failure: anyhow::Error) { unreachable!("a batch job asks the site nothing: log_peer_failure") }
    fn deployment_id(&self) -> String { unreachable!("a batch job asks the site nothing: deployment_id") }
    async fn get_site_client(&self, _deployment_id: &str) -> Result<SiteClient> { unreachable!("a batch job asks the site nothing: get_site_client") }
}
#[async_trait::async_trait]
impl SiteReplicationWiring for SiteWithoutKey {
    fn set_deps(&self, _deps: SrDeps) { unreachable!("a batch job asks the site nothing: set_deps") }
}
#[async_trait::async_trait]
impl SitePeerRpcOperations for SiteWithoutKey {
    async fn peer_join_req(&self, _replication: &ReplState, _arg: admin_types::SRPeerJoinReq) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_join_req") }
    async fn peer_edit_req(&self, _arg: admin_types::PeerInfo) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_edit_req") }
    async fn internal_remove_req(
        &self,
        _replication: &ReplState,
        _object_api: &Arc<dyn ObjectLayer>,
        _rreq: admin_types::SRRemoveReq,
    ) -> Result<()> { unreachable!("a batch job asks the site nothing: internal_remove_req") }
    async fn peer_state_edit_req(&self, _arg: admin_types::SRStateEditReq) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_state_edit_req") }
    async fn site_replication_meta_info(
        &self,
        _replication: &ReplState,
        _obj_api: &Arc<dyn ObjectLayer>,
        _options: admin_types::SRStatusOptions,
    ) -> Result<admin_types::SRInfo> { unreachable!("a batch job asks the site nothing: site_replication_meta_info") }
}
#[async_trait::async_trait]
impl SitePeerReplicationOperations for SiteWithoutKey {
    async fn peer_replicate_iam_item(&self, _item: admin_types::SRIAMItem) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_replicate_iam_item") }
    async fn peer_bucket_op(&self, _object_api: &Arc<dyn ObjectLayer>, _request: &pb::BucketOpRequest) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_bucket_op") }
    async fn peer_replicate_bucket_item(&self, _item: admin_types::SRBucketMeta) -> Result<()> { unreachable!("a batch job asks the site nothing: peer_replicate_bucket_item") }
    async fn get_idp_settings(&self) -> admin_types::IDPSettings { unreachable!("a batch job asks the site nothing: get_idp_settings") }
}
#[async_trait::async_trait]
impl SiteIamRevisionMetrics for SiteWithoutKey {
    fn iam_revision_metrics(&self) -> &IamRevisionMetrics { unreachable!("a batch job asks the site nothing: iam_revision_metrics") }
}
#[async_trait::async_trait]
impl SiteReplicationStartup for SiteWithoutKey {
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> Result<()> { unreachable!("a batch job asks the site nothing: initialize") }
    async fn netperf(&self, _duration: Duration) -> Result<admin_types::SiteNetPerfResult> { unreachable!("a batch job asks the site nothing: netperf") }
}

#[path = "submitter_resolution_tests/job_root_tests.rs"]
mod job_root_tests;
#[path = "submitter_resolution_tests/job_session_tests.rs"]
mod job_session_tests;
