//! A batch job acts as its submitter: the submitter is resolved against the IAM state every time, and anything that no
//! longer matches what was bound at submission ends the job.
use anyhow::{Error, Result};
use crate::common::{
    Failure, allow, auth_of, bare_state, delete_user, disable_user, job_user, request,
    root_credentials, service_account, submitter_of, temporary_credentials,
    temporary_credentials_for,
};
use s3lite_batch::batch_authz::{
    BatchJobSubmitter, BatchJobSubmitterPtr, decode_batch_session_policy, is_batch_job_authz_error,
};
use s3lite_batch::batch_principal::BatchJobPrincipal;
use s3lite_batch::batch_retry::is_batch_job_unavailable;
use s3lite_iam::AuthPorts;
use s3lite_service_core::cmd::{AuthCtx, service};
use s3lite_service_core::cmd::iam_support::SESSION_POLICY_NAME_EXTRACTED;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_testkit::services_server::TestServer;

async fn principal_of(server: &TestServer, submitter: &BatchJobSubmitter) -> Result<BatchJobPrincipal> {
    Some(submitter.clone()).principal(auth_of(server), &Ctx::background()).await
}

fn reason_of(error: &Error) -> String {
    assert!(is_batch_job_authz_error(error), "not a refusal: {error}");
    error.to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_without_a_recorded_submitter_has_to_be_submitted_again() {
    let server = TestServer::start("principal-missing").await;
    let none: Option<BatchJobSubmitter> = None;
    let error = none.principal(auth_of(&server), &Ctx::background()).await.failure();
    assert!(reason_of(&error).contains("submit it again"));
    let without_key = BatchJobSubmitter { version: 1, type_: "user".into(), ..Default::default() };
    assert!(reason_of(&principal_of(&server, &without_key).await.failure()).contains("does not record who submitted"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_of_an_unknown_version_or_type_is_refused() {
    let server = TestServer::start("principal-version").await;
    let mut submitter = submitter_of(&server, &root_credentials());
    submitter.version = 7;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("unsupported batch job submitter version 7"));

    let user = job_user(&server, "alice").await;
    let mut submitter = submitter_of(&server, &user);
    submitter.type_ = "weird".into();
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("submit it again"));

    let mut submitter = submitter_of(&server, &user);
    submitter.access_key = "rootaccesskey".into();
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("has changed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_iam_that_has_not_loaded_is_an_outage_and_not_a_refusal() {
    let server = TestServer::start("principal-iam").await;
    let submitter = submitter_of(&server, &root_credentials());
    let bare = bare_state();
    let error = Some(submitter).principal(AuthCtx::of(bare), &Ctx::background()).await.failure();
    assert!(is_batch_job_unavailable(&error), "{error}");
    assert!(!is_batch_job_authz_error(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_credential_acts_as_the_owner() {
    let server = TestServer::start("principal-root").await;
    let submitter = submitter_of(&server, &root_credentials());
    let principal = principal_of(&server, &submitter).await.unwrap();
    assert_eq!((principal.typ.as_str(), principal.access_key.as_str(), principal.owner), ("root", "rootaccesskey", true));
    assert!(principal.claims.is_empty() && principal.groups.is_empty());
    assert_eq!(principal.auth_ctx().iam.active_cred.read().access_key, "rootaccesskey");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_root_secret_or_a_closed_root_access_ends_the_job() {
    let server = TestServer::start("principal-root-changed").await;
    let submitter = submitter_of(&server, &root_credentials());

    server.app.cells.cfg.api_config.mu.write().root_access = false;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("no longer valid"));
    server.app.cells.cfg.api_config.mu.write().root_access = true;
    principal_of(&server, &submitter).await.unwrap();

    let original = server.app.iam.active_cred.read().clone();
    *server.app.iam.active_cred.write() = auth::Credentials { secret_key: "a-new-root-secret-key".into(), ..original.clone() };
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("has changed"));
    *server.app.iam.active_cred.write() = original;
    principal_of(&server, &submitter).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_acts_with_its_own_identity_and_is_never_the_owner() {
    let server = TestServer::start("principal-user").await;
    let user = job_user(&server, "alice").await;
    let submitter = submitter_of(&server, &user);
    let principal = principal_of(&server, &submitter).await.unwrap();
    assert_eq!((principal.typ.as_str(), principal.access_key.as_str(), principal.owner, principal.temp, principal.service), ("user", "alice", false, false, false));
    assert!(principal.claims.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_that_is_gone_disabled_or_replaced_ends_the_job() {
    let server = TestServer::start("principal-user-gone").await;
    let user = job_user(&server, "alice").await;
    let submitter = submitter_of(&server, &user);

    disable_user(&server, "alice").await;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("no longer valid"));

    delete_user(&server, "alice").await;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("no longer valid"));

    // the same access key with another secret is another credential
    server.add_user("alice", "another-alice-secret", None).await;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("has changed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_acts_with_the_claims_of_its_token() {
    let server = TestServer::start("principal-service").await;
    job_user(&server, "alice").await;
    let service = service_account(&server, "alice", None).await;
    let submitter = submitter_of(&server, &service);
    let principal = principal_of(&server, &submitter).await.unwrap();
    assert_eq!((principal.typ.as_str(), principal.parent_user.as_str(), principal.service, principal.temp, principal.owner), ("service-account", "alice", true, false, false));
    assert_eq!(principal.claims.get("parent").and_then(|claim| claim.as_str()), Some("alice"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_of_the_root_user_is_an_owner_unless_it_has_a_session_policy() {
    let server = TestServer::start("principal-service-root").await;
    let inherited = service_account(&server, "rootaccesskey", None).await;
    let principal = principal_of(&server, &submitter_of(&server, &inherited)).await.unwrap();
    assert!(principal.owner);

    let session: s3lite_services::pkg::policy::Policy = s3lite_services::pkg::policy::parse_config(allow(&["s3:GetObject"], &["arn:aws:s3:::*"]).as_bytes()).unwrap();
    let limited = service_account(&server, "rootaccesskey", Some(session)).await;
    let principal = principal_of(&server, &submitter_of(&server, &limited)).await.unwrap();
    assert!(!principal.owner, "a session policy takes the ownership away");
    assert!(principal.claims.contains_key(s3lite_services::pkg::policy::SESSION_POLICY_NAME));

    server.app.cells.cfg.api_config.mu.write().root_access = false;
    let error = principal_of(&server, &submitter_of(&server, &inherited)).await.failure();
    assert!(reason_of(&error).contains("no longer valid"), "a derived credential of the root needs the root access");
    server.app.cells.cfg.api_config.mu.write().root_access = true;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_temporary_credential_acts_with_its_claims_until_it_expires() {
    let server = TestServer::start("principal-temporary").await;
    job_user(&server, "alice").await;
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", None).await;
    let submitter = submitter_of(&server, &temporary);
    let principal = principal_of(&server, &submitter).await.unwrap();
    assert_eq!((principal.typ.as_str(), principal.temp, principal.service, principal.owner), ("temporary", true, false, false));
    assert!(principal.claims.contains_key("exp"));

    // a session policy of the token is decoded for the evaluation
    let limited = temporary_credentials(&server, "alice", "policy-of-alice", Some(&allow(&["s3:GetObject"], &["arn:aws:s3:::*"]))).await;
    let principal = principal_of(&server, &submitter_of(&server, &limited)).await.unwrap();
    assert!(principal.claims.contains_key(&*SESSION_POLICY_NAME_EXTRACTED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_temporary_credential_whose_token_no_longer_verifies_ends_the_job() {
    let server = TestServer::start("principal-token").await;
    job_user(&server, "alice").await;
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", None).await;
    let submitter = submitter_of(&server, &temporary);
    principal_of(&server, &submitter).await.unwrap();

    // the token is signed with the secret of the root credential: with another one it cannot be verified
    let original = server.app.iam.active_cred.read().clone();
    *server.app.iam.active_cred.write() = auth::Credentials { secret_key: "a-new-root-secret-key".into(), ..original.clone() };
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("no longer valid"));
    *server.app.iam.active_cred.write() = original;
    principal_of(&server, &submitter).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_temporary_credential_that_has_expired_ends_the_job() {
    let server = TestServer::start("principal-expired").await;
    job_user(&server, "alice").await;
    let temporary = temporary_credentials_for(&server, "alice", "policy-of-alice", None, 3).await;
    let submitter = submitter_of(&server, &temporary);
    principal_of(&server, &submitter).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(4600)).await;
    assert!(reason_of(&principal_of(&server, &submitter).await.failure()).contains("no longer valid"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_policy_claim_is_decoded_for_the_evaluation() {
    use base64::Engine;
    let mut claims: std::collections::HashMap<String, serde_json::Value> = std::collections::HashMap::new();
    decode_batch_session_policy(&mut claims).unwrap();
    assert!(claims.is_empty(), "no session policy, nothing to decode");

    claims.insert(s3lite_services::pkg::policy::SESSION_POLICY_NAME.into(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode("{\"Version\":\"2012-10-17\"}")));
    decode_batch_session_policy(&mut claims).unwrap();
    assert_eq!(claims.get(&*SESSION_POLICY_NAME_EXTRACTED).and_then(|claim| claim.as_str()), Some("{\"Version\":\"2012-10-17\"}"));

    claims.insert(s3lite_services::pkg::policy::SESSION_POLICY_NAME.into(), serde_json::json!(5));
    assert!(decode_batch_session_policy(&mut claims).is_err(), "the claim is text");
    claims.insert(s3lite_services::pkg::policy::SESSION_POLICY_NAME.into(), serde_json::json!("%%% not base64 %%%"));
    assert!(decode_batch_session_policy(&mut claims).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_authorization_of_a_list_of_requests_stops_at_the_first_denial() {
    let server = TestServer::start("principal-authorize-list").await;
    let user = job_user(&server, "alice").await;
    let submitter = submitter_of(&server, &user);
    let allowed = request(s3lite_services::pkg::policy::GET_OBJECT_ACTION, "bucket", "key");
    let refused = request(s3lite_services::pkg::policy::DELETE_BUCKET_ACTION, "bucket", "");
    Some(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&allowed)).await.unwrap();
    let error = Some(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), &[allowed.clone(), refused.clone()]).await.failure();
    assert!(reason_of(&error).contains("is not allowed"));
    // the pointer shapes of the submitter answer the same
    submitter.authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&allowed)).await.unwrap();
    std::sync::Arc::new(submitter.clone()).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&allowed)).await.unwrap();
    Some(std::sync::Arc::new(submitter.clone())).authorize(auth_of(&server), &Ctx::background(), std::slice::from_ref(&allowed)).await.unwrap();
    assert!(submitter.principal(auth_of(&server), &Ctx::background()).await.is_ok());
    assert!(std::sync::Arc::new(submitter.clone()).principal(auth_of(&server), &Ctx::background()).await.is_ok());
    assert!(Some(std::sync::Arc::new(submitter)).principal(auth_of(&server), &Ctx::background()).await.is_ok());
}
