//! The request that starts a batch job: its signature is verified, the caller needs the permission to start batch jobs, and
//! an outage of a dependency is a 503 and not a refusal.
use anyhow::anyhow;
use crate::common::{bare_state, root_credentials, signed_head};
use s3lite_batch::batch_retry::{batch_service_unavailable, validate_batch_job_admin_req};
use s3lite_config::internal::config::api;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_types::cmd::bucket_options::BucketOptions;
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

const TARGET: &str = "/admin/v3/start-job";

fn signed_as(credentials: &auth::Credentials) -> ReqHead {
    signed_head("POST", TARGET, b"definition", (credentials.access_key.as_str(), credentials.secret_key.as_str(), credentials.session_token.as_str()), "s3")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_credential_may_start_a_batch_job() {
    let server = TestServer::start("admin-request-root").await;
    let (api, credentials) = validate_batch_job_admin_req(server.app, &Ctx::background(), &signed_as(&root_credentials())).await.unwrap();
    assert_eq!(credentials.access_key, "rootaccesskey");
    assert!(api.get_bucket_info(&Ctx::background(), "none", BucketOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_needs_the_permission_to_start_batch_jobs() {
    let server = TestServer::start("admin-request-user").await;
    let allowed = server.add_user("starter", "starter-secret-key", Some(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["admin:StartBatchJob"]}]}"#)).await;
    let (_, credentials) = validate_batch_job_admin_req(server.app, &Ctx::background(), &signed_as(&allowed)).await.unwrap();
    assert_eq!(credentials.access_key, "starter");

    let refused = server.add_user("bystander", "bystander-secret-key", None).await;
    let error = validate_batch_job_admin_req(server.app, &Ctx::background(), &signed_as(&refused)).await.err().expect("an error");
    assert_eq!(error.code, "AccessDenied");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_with_a_signature_that_does_not_verify_is_refused() {
    let server = TestServer::start("admin-request-signature").await;
    let forged = auth::Credentials { secret_key: "not-the-root-secret-key".into(), ..root_credentials() };
    let error = validate_batch_job_admin_req(server.app, &Ctx::background(), &signed_as(&forged)).await.err().expect("an error");
    assert_eq!(error.code, "SignatureDoesNotMatch");
    let unknown = auth::Credentials { access_key: "stranger".into(), secret_key: "stranger-secret-key".into(), ..Default::default() };
    assert!(validate_batch_job_admin_req(server.app, &Ctx::background(), &signed_as(&unknown)).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_is_not_up_does_not_take_the_request() {
    let _server = TestServer::start("admin-request-down").await;
    let error = validate_batch_job_admin_req(bare_state(), &Ctx::background(), &signed_as(&root_credentials())).await.err().expect("an error");
    assert_eq!(error.code, "XMinioServerNotInitialized");
}

#[test]
fn an_unavailable_dependency_is_answered_with_a_service_unavailable() {
    let answer = batch_service_unavailable(&anyhow!("IAM is loading"));
    assert_eq!((answer.code.as_str(), answer.http_status_code, answer.description.as_str()), ("ServiceUnavailable", 503, "IAM is loading"));
}
