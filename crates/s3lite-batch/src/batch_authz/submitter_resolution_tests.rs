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

#[tokio::test]
async fn a_job_recorded_by_another_submitter_version_is_not_resolved() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let mut submitter = bound(app, &cred);
    submitter.version = BATCH_JOB_SUBMITTER_VERSION + 1;

    let error = refusal_of(app, Some(submitter)).await;
    assert!(reason(&error).contains("unsupported batch job submitter version 2"), "the job says which version it was written by: {error}");
    assert!(!is_batch_job_unavailable(&error), "a version we cannot read is a decision, not a temporary failure");
}

#[tokio::test]
async fn a_job_that_records_no_submitter_is_refused() {
    let app = state_holding("worker-key", record(&account("worker-key", "secret", "worker-key")));

    let error = refusal_of(app, None::<BatchJobSubmitter>).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a job queued by an earlier release is never authorized");

    // The same for a record that names no account: it says nothing about who submitted the job.
    let anonymous = BatchJobSubmitter { version: BATCH_JOB_SUBMITTER_VERSION, type_: BATCH_SUBMITTER_USER.to_string(), ..Default::default() };
    assert_eq!(reason(&refusal_of(app, Some(anonymous)).await), (*ERR_BATCH_JOB_RESUBMIT).to_string());
}

#[tokio::test]
async fn nothing_is_decided_while_the_identity_store_is_loading() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_with_batch_authz(TestIam::default(), TestBatchPolicies::default());
    let mut root = app.iam.active_cred.write();
    root.access_key = ROOT_KEY.to_string();
    root.secret_key = ROOT_SECRET.to_string();
    drop(root);
    let submitter = BatchJobSubmitter { version: BATCH_JOB_SUBMITTER_VERSION, type_: BATCH_SUBMITTER_USER.to_string(), access_key: cred.access_key.clone(), parent_user: cred.parent_user.clone(), binding: batch_submitter_binding(BATCH_SUBMITTER_USER, &cred), ..Default::default() };

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "a store that has not loaded cannot say whether the submitter still holds: {error}");
    assert!(!is_batch_job_authz_error(&error), "the store is not saying anything about the submitter: this is not a decision");
}

#[tokio::test]
async fn a_submitter_of_an_unknown_kind_has_to_submit_the_job_again() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = BatchJobSubmitter { type_: "instance-role".to_string(), binding: batch_submitter_binding("instance-role", &cred), ..bound(app, &cred) };

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a kind of credential the resolver does not know is not guessed at");
}

#[tokio::test]
async fn the_root_credential_acts_as_the_root_owner_of_its_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let root = auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };
    let submitter = bound(app, &root);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_ROOT, "the root credential is bound as itself");
    assert_eq!(submitter.parent_user, "", "root has no parent record");

    let principal = resolve(app, submitter).await.expect("the root credential is still the one that submitted the job");
    assert_eq!(principal.typ, BATCH_SUBMITTER_ROOT);
    assert_eq!(principal.access_key, ROOT_KEY);
    assert!(principal.owner, "a root job runs with the authority of the account");
    assert!(!principal.temp && !principal.service);
}

#[tokio::test]
async fn a_root_job_is_refused_while_root_access_is_turned_off() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let root = auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() };
    let submitter = bound(app, &root);
    app.cells.cfg.api_config.mu.write().root_access = false;

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a disabled root account cannot run a job even when the binding still matches");
}

#[tokio::test]
async fn a_rotated_root_secret_ends_the_root_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let submitter = bound(app, &auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() });
    app.iam.active_cred.write().secret_key = "a-rotated-root-secret".to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job was submitted with the old root secret");
}

#[tokio::test]
async fn a_key_promoted_to_root_is_no_longer_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    app.iam.active_cred.write().access_key = cred.access_key.clone();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the same access key now names the root account, not the account that submitted the job");
}

#[tokio::test]
async fn a_deleted_credential_is_not_a_valid_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let gone = UserIdentity { deleted: true, ..record(&cred) };
    let app = state_with_batch_authz(TestIam::holding("worker-key", gone), TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = ROOT_KEY.to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a removed account cannot act any more, whatever its binding says");
}

#[tokio::test]
async fn an_identity_store_that_cannot_answer_leaves_the_job_for_a_later_start() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let app = state_with_batch_authz(TestIam::unreachable(), TestBatchPolicies::default());
    app.iam.active_cred.write().access_key = ROOT_KEY.to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "an outage is not a revocation: {error}");
    assert!(!is_batch_job_authz_error(&error), "the store failure is reported as itself");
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

#[tokio::test]
async fn a_rotated_secret_is_not_the_credential_that_submitted_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    let rotated = auth::Credentials { secret_key: "a-rotated-secret".to_string(), ..cred.clone() };
    let app = state_holding("worker-key", record(&rotated));
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job may not act with a secret it was never given");
}

#[tokio::test]
async fn a_reissued_session_token_is_not_the_credential_that_submitted_the_job() {
    let token = signed_session_token(r#"{"accessKey":"session-key","exp":4000000000}"#, "temp-secret");
    let cred = temp_account(&token);
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let reissued = temp_account(&signed_session_token(r#"{"accessKey":"session-key","exp":4000000001}"#, "temp-secret"));
    let app = state_holding("session-key", record(&reissued));
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "a new session of the same account is a different credential");
}

#[tokio::test]
async fn a_credential_recreated_under_the_same_key_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // The account was removed and created again: the same access key, a new record behind it.
    let recreated = UserIdentity { revoked_before: Timestamp::from_secs_nanos(3_000_000_000, 0), ..record(&cred) };
    let app = state_holding("worker-key", recreated);
    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the revocation boundary of the record says the old credential is gone");
}

#[tokio::test]
async fn an_edit_that_keeps_the_credential_keeps_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // A description, a later expiry, a refreshed group list: the credential itself is untouched, so the job keeps running
    // and reads the new groups on this start.
    let edited = UserIdentity { updated_at: Timestamp::from_secs_nanos(2_000_000_000, 0), credentials: auth::Credentials { groups: vec!["readers".to_string()], ..cred.clone() }, ..Default::default() };
    let app = state_holding("worker-key", edited);
    let principal = resolve(app, submitter).await.expect("an edit that keeps the credential keeps the job");
    assert_eq!(principal.groups, vec!["readers".to_string()], "the groups are read again for every start");
    assert_eq!(principal.typ, BATCH_SUBMITTER_USER);
}

#[tokio::test]
async fn an_account_of_the_root_acts_as_the_owner_of_its_job() {
    let cred = account("worker-key", "secret", ROOT_KEY);
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    let principal = resolve(app, submitter).await.expect("the credential is still the one that was bound");
    assert!(principal.owner, "a credential whose parent is the root account carries the authority of the account");
    assert!(!principal.temp && !principal.service);
}

#[tokio::test]
async fn an_owner_job_is_refused_while_root_access_is_turned_off() {
    let cred = account("worker-key", "secret", ROOT_KEY);
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    app.cells.cfg.api_config.mu.write().root_access = false;

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a job that would act as the account is refused while the account itself is disabled");
}

#[tokio::test]
async fn a_temporary_credential_carries_the_claims_of_its_session_token() {
    let cred = temp_account(&signed_session_token(r#"{"accessKey":"session-key","exp":4000000000,"policy":"inherited"}"#, "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_TEMPORARY);

    let principal = resolve(app, submitter).await.expect("the token of the session still verifies");
    assert!(principal.temp, "a session token that expires is a temporary credential");
    assert_eq!(principal.typ, BATCH_SUBMITTER_TEMPORARY);
    assert_eq!(principal.claims.get("policy").and_then(serde_json::Value::as_str), Some("inherited"), "the claims of the token are evaluated with the job");
    assert!(principal.owner, "a session of the root account acts with the authority of the account");
}

#[tokio::test]
async fn a_session_policy_claim_takes_the_job_out_of_the_root_account() {
    let narrowed = base64::engine::general_purpose::STANDARD.encode(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#);
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":"{narrowed}"}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let principal = resolve(app, submitter).await.expect("a session policy narrows the job, it does not invalidate it");
    assert!(principal.claims.contains_key(policy::SESSION_POLICY_NAME), "the claim itself is kept for the policy evaluator");
    assert!(principal.claims.contains_key(&*crate::SESSION_POLICY_NAME_EXTRACTED), "and the decoded document is what the job evaluates");
    assert!(!principal.owner, "a job narrowed by a session policy is not the account acting");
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

#[tokio::test]
async fn a_site_signing_key_that_cannot_be_read_leaves_the_job_for_a_later_start() {
    let cred = temp_account("not-a-session-token");
    let app = state_holding("session-key", record(&cred));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(SiteWithoutKey)));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert!(is_batch_job_unavailable(&error), "a signing key the site cannot hand over is an outage, not a credential that stopped being valid: {error}");
    assert!(reason(&error).contains("token signing key"), "the job names the dependency it could not read: {error}");
}

#[tokio::test]
async fn a_session_token_that_cannot_be_verified_ends_the_job() {
    let cred = temp_account("not-a-session-token");
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a token no signing key of this deployment issued cannot authorize a job");
}

#[tokio::test]
async fn every_request_of_the_job_is_authorized_as_its_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let allow = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document");
    let app = state_with_batch_authz(TestIam::holding("worker-key", record(&cred)), TestBatchPolicies { mapped: Some(allow), ..Default::default() });
    let submitter = bound(app, &cred);
    let requests = [
        BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() },
        BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "b.jpg".to_string(), ..Default::default() },
    ];

    Some(submitter).authorize(AuthCtx::of(app), &Ctx::background(), &requests).await.expect("the policy of the submitter allows both objects");
}

#[tokio::test]
async fn a_request_the_submitter_is_not_allowed_refuses_the_whole_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let requests = [BatchAuthzRequest { action: policy::DELETE_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }];

    let error = Some(submitter).authorize(AuthCtx::of(app), &Ctx::background(), &requests).await.unwrap_err();
    assert!(is_batch_job_authz_error(&error), "a refusal of the submitter is a decision about the job");
    assert_eq!(reason(&error), "the batch job submitter is not allowed s3:DeleteObject on photos/a.jpg");
}

#[tokio::test]
async fn the_pointer_shapes_of_a_submitter_resolve_the_same_principal() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();

    assert_eq!(submitter.principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "the value held by the job record");
    let shared = Arc::new(submitter.clone());
    assert_eq!(shared.principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "the same record behind a shared pointer");
    assert_eq!(Some(shared).principal(auth.clone(), &ctx).await.unwrap().access_key, "worker-key", "an optional shared pointer");
    let missing: Option<Arc<BatchJobSubmitter>> = None;
    let error = match missing.principal(auth, &ctx).await {
        Ok(_) => panic!("a nil pointer cannot resolve a principal"),
        Err(error) => error,
    };
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a nil pointer is the same job without a submitter");
}
#[tokio::test]
async fn every_pointer_shape_authorizes_the_requests_of_the_job() {
    let cred = account("worker-key", "secret", "worker-key");
    let allow = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document");
    let app = state_with_batch_authz(TestIam::holding("worker-key", record(&cred)), TestBatchPolicies { mapped: Some(allow), ..Default::default() });
    let submitter = bound(app, &cred);
    let auth = AuthCtx::of(app);
    let ctx = Ctx::background();
    let requests = [BatchAuthzRequest { action: policy::GET_OBJECT_ACTION, bucket: "photos".to_string(), object: "a.jpg".to_string(), ..Default::default() }];

    submitter.authorize(auth.clone(), &ctx, &requests).await.expect("the job record that holds the submitter by value");
    let shared = Arc::new(submitter.clone());
    shared.authorize(auth.clone(), &ctx, &requests).await.expect("the same record behind a shared pointer");
    Some(shared).authorize(auth.clone(), &ctx, &requests).await.expect("an optional shared pointer");
    let missing: Option<Arc<BatchJobSubmitter>> = None;
    let error = missing.authorize(auth, &ctx, &requests).await.unwrap_err();
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a nil pointer authorizes nothing, as the job that records no submitter");
}

#[tokio::test]
async fn a_root_account_replaced_by_another_access_key_ends_the_root_job() {
    let app = state_holding("unused", record(&account("unused", "unused-secret", "unused")));
    let submitter = bound(app, &auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), ..Default::default() });
    // The account was removed and a different key is now the root of this deployment.
    app.iam.active_cred.write().access_key = "a-different-root-key".to_string();

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the record the job was bound to is no longer the root credential at all");
}

#[tokio::test]
async fn a_credential_that_changed_its_kind_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);
    assert_eq!(submitter.type_, BATCH_SUBMITTER_USER, "a plain account key is bound as a user");

    // The same access key now names a session credential: a different kind of authority.
    let now_temporary = auth::Credentials { session_token: "a-reissued-session-token".to_string(), expiration: Timestamp::from_secs_nanos(4_000_000_000, 0), ..cred.clone() };
    let app = state_holding("worker-key", record(&now_temporary));

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "the job was submitted as an account key, not as a session");
}

#[tokio::test]
async fn a_credential_moved_under_another_parent_is_not_the_submitter() {
    let cred = account("worker-key", "secret", "worker-key");
    let app = state_holding("worker-key", record(&cred));
    let submitter = bound(app, &cred);

    // The same key and secret, now owned by a different account: the kind is unchanged, the authority is not.
    let moved = auth::Credentials { parent_user: "another-account".to_string(), ..cred.clone() };
    let app = state_holding("worker-key", record(&moved));

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_CHANGED).to_string(), "a credential that answers to another account is not the one that submitted the job");
}


// The session policy claim of a token that is not text at all: the JWT layer reads only text claims, so it lets a
// number through, and the job is the place where it turns into a refusal.
#[tokio::test]
async fn a_session_policy_claim_that_is_not_text_ends_the_job() {
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":42}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a session policy that is not text is not a policy the job may run under");
    assert!(!is_batch_job_unavailable(&error), "a claim of the wrong type is a decision, not a temporary failure");
}

#[tokio::test]
async fn a_session_policy_that_cannot_be_decoded_ends_the_job() {
    let cred = temp_account(&signed_session_token(&format!(r#"{{"accessKey":"session-key","exp":4000000000,"{policy}":"not base64 at all!"}}"#, policy = policy::SESSION_POLICY_NAME), "temp-secret"));
    let app = state_holding("session-key", record(&cred));
    let submitter = bound(app, &cred);

    let error = refusal_of(app, Some(submitter)).await;
    assert_eq!(reason(&error), (*ERR_BATCH_JOB_INVALID).to_string(), "a session whose policy the server cannot read is not a policy the job may run under");
}
