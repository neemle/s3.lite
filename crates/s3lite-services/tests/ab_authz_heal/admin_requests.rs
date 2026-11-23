//! The caller of an admin or STS request: who signed it, and whether the IAM lets that caller do what the admin action says.
use s3lite_iam::AuthPorts;
use s3lite_notify::internal::event::target;
use s3lite_ports::hubs::iam::ServiceAccountAdministration;
use s3lite_request_auth::validate_admin_signature_with;
use s3lite_request_auth::auth_handler::{
    check_admin_request_auth_with, must_get_claims_from_head_with, signed_sts_caller,
};
use s3lite_service_core::cmd::{AuthCtx, service};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_INVALID_ACCESS_KEY_ID, ERR_NONE, ERR_SIGNATURE_DOES_NOT_MATCH,
};
use s3lite_types::reloc::iam::NewServiceAccountOpts;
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
use crate::support::{request_head, signed_head};
use bytes::Bytes;
use s3lite_ctx::Ctx;
use s3lite_services::internal::{auth, logger};
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{TestServer, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};

fn admin_policy(actions: &[&str]) -> String {
    serde_json::json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": actions}]}).to_string()
}

fn root_head(target: &str) -> ReqHead {
    signed_head("GET", target, b"", (ROOT_ACCESS_KEY, ROOT_SECRET_KEY, ""), "s3")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_root_user_is_recognized_and_recorded_in_the_request_info() {
    let server = TestServer::start("admin-root").await;
    let auth = AuthCtx::of(server.app);
    let ctx = logger::set_req_info(&Ctx::background(), logger::ReqInfo::default());
    let (cred, owner, code) = validate_admin_signature_with(&auth, &ctx, &root_head("/minio/admin/v3/info"), "").await;
    assert_eq!(code, ERR_NONE);
    assert!(owner);
    assert_eq!(cred.access_key, ROOT_ACCESS_KEY);
    let info = logger::get_req_info(&ctx).unwrap();
    assert_eq!(info.cred.get().access_key, ROOT_ACCESS_KEY);
    assert!(info.owner.get());

    // a request without request info is verified all the same
    let (_, _, code) = validate_admin_signature_with(&auth, &Ctx::background(), &root_head("/minio/admin/v3/info"), "").await;
    assert_eq!(code, ERR_NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_secret_an_unknown_key_and_an_unsigned_request_are_refused() {
    let server = TestServer::start("admin-refused").await;
    let auth = AuthCtx::of(server.app);
    let ctx = Ctx::background();
    let wrong_secret = signed_head("GET", "/minio/admin/v3/info", b"", (ROOT_ACCESS_KEY, "not-the-secret-at-all", ""), "s3");
    assert_eq!(validate_admin_signature_with(&auth, &ctx, &wrong_secret, "").await.2, ERR_SIGNATURE_DOES_NOT_MATCH);
    let unknown = signed_head("GET", "/minio/admin/v3/info", b"", ("nobodyhere", "nobodyhere-secret-key", ""), "s3");
    assert_eq!(validate_admin_signature_with(&auth, &ctx, &unknown, "").await.2, ERR_INVALID_ACCESS_KEY_ID);
    let unsigned = request_head("GET", "/minio/admin/v3/info");
    assert_ne!(validate_admin_signature_with(&auth, &ctx, &unsigned, "").await.2, ERR_NONE);
    let (_, code) = check_admin_request_auth_with(&auth, &ctx, &unsigned, policy::SERVER_INFO_ADMIN_ACTION, "").await;
    assert_ne!(code, ERR_NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admin_action_needs_the_right_in_the_policy_of_the_caller() {
    let server = TestServer::start("admin-actions").await;
    let auth = AuthCtx::of(server.app);
    let ctx = logger::set_req_info(&Ctx::background(), logger::ReqInfo::default());
    let (cred, code) = check_admin_request_auth_with(&auth, &ctx, &root_head("/minio/admin/v3/info"), policy::SERVER_INFO_ADMIN_ACTION, "").await;
    assert_eq!((cred.access_key.as_str(), code), (ROOT_ACCESS_KEY, ERR_NONE));

    let operator = server.add_user("operator", "operatorsecret12345", Some(&admin_policy(&["admin:ServerInfo"]))).await;
    let plain = server.add_user("plainuser", "plainusersecret1234", None).await;
    let signed = |user: &auth::Credentials, secret: &str| signed_head("GET", "/minio/admin/v3/info", b"", (user.access_key.as_str(), secret, ""), "s3");

    let ctx = logger::set_req_info(&Ctx::background(), logger::ReqInfo::default());
    let (_, code) = check_admin_request_auth_with(&auth, &ctx, &signed(&operator, "operatorsecret12345"), policy::SERVER_INFO_ADMIN_ACTION, "").await;
    assert_eq!(code, ERR_NONE);
    let (denied, code) = check_admin_request_auth_with(&auth, &ctx, &signed(&operator, "operatorsecret12345"), policy::HEAL_ADMIN_ACTION, "").await;
    assert_eq!((denied.access_key.as_str(), code), ("operator", ERR_ACCESS_DENIED));
    let (_, code) = check_admin_request_auth_with(&auth, &ctx, &signed(&plain, "plainusersecret1234"), policy::SERVER_INFO_ADMIN_ACTION, "").await;
    assert_eq!(code, ERR_ACCESS_DENIED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_assume_role_request_is_signed_for_sts_by_a_plain_user() {
    let server = TestServer::start("admin-sts").await;
    let auth = AuthCtx::of(server.app);
    let ctx = Ctx::background();
    let user = server.add_user("assumer", "assumersecret123456", None).await;
    let body = Bytes::from_static(b"Action=AssumeRole&Version=2011-06-15");
    let signed = signed_head("POST", "/", &body, ("assumer", "assumersecret123456", ""), "sts");
    let (caller, code) = signed_sts_caller(&auth, &ctx, &signed, &body).await;
    assert_eq!((caller.access_key.as_str(), code), (user.access_key.as_str(), ERR_NONE));

    // the signature covers the body that was sent
    let (caller, code) = signed_sts_caller(&auth, &ctx, &signed, &Bytes::from_static(b"Action=Other")).await;
    assert_ne!(code, ERR_NONE);
    assert!(caller.access_key.is_empty());

    // a request for s3 is not one for sts
    let for_s3 = signed_head("POST", "/", &body, ("assumer", "assumersecret123456", ""), "s3");
    assert_ne!(signed_sts_caller(&auth, &ctx, &for_s3, &body).await.1, ERR_NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_or_a_request_with_a_session_token_cannot_assume_a_role() {
    let server = TestServer::start("admin-sts-denied").await;
    let auth = AuthCtx::of(server.app);
    let ctx = Ctx::background();
    let parent = server.add_user("parentrole", "parentrolesecret123", None).await;
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let (service, _) = iam_sys.new_service_account(&ctx, &parent.access_key, Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    let body = Bytes::from_static(b"Action=AssumeRole&Version=2011-06-15");
    let signed = signed_head("POST", "/", &body, (service.access_key.as_str(), service.secret_key.as_str(), service.session_token.as_str()), "sts");
    let (caller, code) = signed_sts_caller(&auth, &ctx, &signed, &body).await;
    assert_ne!(code, ERR_NONE, "a service account (or its token) is refused, never given a role");
    assert!(caller.access_key.is_empty());

    // the token of a user that is not temporary still has no place in an AssumeRole request
    let with_token = signed_head("POST", "/?X-Amz-Security-Token=abc", &body, ("parentrole", "parentrolesecret123", ""), "sts");
    assert_ne!(signed_sts_caller(&auth, &ctx, &with_token, &body).await.1, ERR_NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_claims_of_the_session_token_of_a_request_are_empty_without_a_valid_token() {
    let server = TestServer::start("admin-claims").await;
    let auth = AuthCtx::of(server.app);
    assert!(must_get_claims_from_head_with(&auth, &request_head("GET", "/")).is_empty());
    assert!(must_get_claims_from_head_with(&auth, &request_head("GET", "/?X-Amz-Security-Token=not-a-token")).is_empty());
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 600));
    claims.insert("custom".into(), serde_json::json!("value"));
    let temporary = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    let head = request_head("GET", &format!("/?X-Amz-Security-Token={}", temporary.session_token));
    assert_eq!(must_get_claims_from_head_with(&auth, &head).get("custom"), Some(&serde_json::json!("value")));
}
