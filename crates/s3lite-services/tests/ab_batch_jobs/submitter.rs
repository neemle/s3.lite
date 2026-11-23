//! The identity a batch job is bound to when it is submitted.
use anyhow::Error;
use crate::common::{
    Failure, auth_of, bare_state, job_user, root_credentials, service_account, submitter_of,
    temporary_credentials,
};
use s3lite_batch::batch_authz::{
    batch_submitter_binding, batch_submitter_type, is_batch_job_authz_error,
    new_batch_job_submitter_with,
};
use s3lite_batch::batch_retry::is_batch_job_unavailable;
use s3lite_iam::{AuthPorts, new_iam_handle, new_iam_sys_with};
use s3lite_ports::hubs::iam::CredentialLookup;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, service};
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::domain::types::typed_errors::PeerError;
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
use s3lite_services::internal::auth;
use s3lite_testkit::services_server::TestServer;

fn denied(error: &Error) -> bool {
    is_batch_job_authz_error(error)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_credential_is_bound_without_a_stored_identity() {
    let server = TestServer::start("submitter-root").await;
    let submitter = submitter_of(&server, &root_credentials());
    assert_eq!((submitter.type_.as_str(), submitter.access_key.as_str(), submitter.version), ("root", "rootaccesskey", 1));
    assert!(!submitter.binding.is_empty());
    assert!(submitter.parent_user.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_credential_must_prove_its_secret() {
    let server = TestServer::start("submitter-root-secret").await;
    let wrong = auth::Credentials { secret_key: "not-the-root-secret".into(), ..root_credentials() };
    let error = new_batch_job_submitter_with(&auth_of(&server), &wrong).failure();
    assert!(denied(&error));
    assert!(error.to_string().contains("changed"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn credentials_without_an_access_key_are_not_valid() {
    let server = TestServer::start("submitter-empty").await;
    let error = new_batch_job_submitter_with(&auth_of(&server), &auth::Credentials::default()).failure();
    assert!(denied(&error));
    assert!(error.to_string().contains("no longer valid"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_is_bound_with_the_type_the_stored_identity_has() {
    let server = TestServer::start("submitter-user").await;
    let user = job_user(&server, "alice").await;
    let submitter = submitter_of(&server, &user);
    assert_eq!((submitter.type_.as_str(), submitter.access_key.as_str()), ("user", "alice"));
    assert!(submitter.parent_user.is_empty());
    assert_eq!(submitter.binding, batch_submitter_binding("user", &user));
    assert_ne!(submitter.binding, batch_submitter_binding("user", &auth::Credentials { secret_key: "other-secret-key".into(), ..user.clone() }));
    assert_eq!(batch_submitter_type(&user), "user");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_credential_that_differs_from_the_stored_one_is_refused() {
    let server = TestServer::start("submitter-changed").await;
    let user = job_user(&server, "bob").await;
    let auth = auth_of(&server);
    for changed in [
        auth::Credentials { secret_key: "another-secret-key".into(), ..user.clone() },
        auth::Credentials { session_token: "token".into(), ..user.clone() },
        auth::Credentials { parent_user: "someone".into(), ..user.clone() },
    ] {
        let error = new_batch_job_submitter_with(&auth, &changed).failure();
        assert!(denied(&error), "{error}");
    }
    let unknown = auth::Credentials { access_key: "nobody".into(), secret_key: "nobody-secret-key".into(), ..Default::default() };
    assert!(denied(&new_batch_job_submitter_with(&auth, &unknown).failure()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_running_iam_the_lookup_of_the_identity_is_unavailable_and_no_refusal() {
    let bare = bare_state();
    *bare.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(bare)));
    let credentials = auth::Credentials { access_key: "alice".into(), secret_key: "alice-secret-key".into(), ..Default::default() };
    let error = new_batch_job_submitter_with(&AuthCtx::of(bare), &credentials).failure();
    assert!(is_batch_job_unavailable(&error), "{error}");
    assert!(!denied(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_and_a_temporary_credential_have_their_own_types() {
    let server = TestServer::start("submitter-kinds").await;
    job_user(&server, "carol").await;
    let service = service_account(&server, "carol", None).await;
    let service_submitter = submitter_of(&server, &service);
    assert_eq!((service_submitter.type_.as_str(), service_submitter.parent_user.as_str()), ("service-account", "carol"));
    assert_eq!(batch_submitter_type(&service), "service-account");

    let temporary = temporary_credentials(&server, "carol", "policy-of-carol", None).await;
    let temporary_submitter = submitter_of(&server, &temporary);
    assert_eq!((temporary_submitter.type_.as_str(), temporary_submitter.parent_user.as_str()), ("temporary", "carol"));
    assert_eq!(batch_submitter_type(&temporary), "temporary");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_identity_record_needs_an_initialized_iam() {
    let server = TestServer::start("submitter-record").await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    job_user(&server, "dave").await;
    let (identity, found) = iam_sys.identity_record("dave").unwrap();
    assert!(found);
    assert_eq!(identity.credentials.access_key, "dave");
    let (_, found) = iam_sys.identity_record("unknown-user").unwrap();
    assert!(!found);

    let uninitialized = new_iam_sys_with(AuthCtx::of(bare_state()));
    let error = uninitialized.identity_record("dave").failure();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
}
