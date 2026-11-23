//! Who may send the internal controls of a replication request: an authenticated principal with the permission, whose
//! signature covers the controls.
use crate::bed::{request_ctx, root_credentials, user_without_rights};
use crate::prelude::auth;
use s3lite_ctx::Ctx;
use s3lite_notify::internal::event::target;
use s3lite_replication::replication_trust::{evaluate_replication_trust, replication_permission_allowed};
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, ObjRef};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE};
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
use crate::support::TestServer;
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_services::internal::auth::Credentials;
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;

const BUCKET: &str = "src";
const OBJECT: &str = "dir/object";

/// A SigV4 head of a PUT of the object that carries the headers; those of `after` are added when the signature is made.
fn signed_head(credentials: (&str, &str), signed: &[(&str, &str)], unsigned: &[(&str, &str)]) -> ReqHead {
    let target = format!("/{BUCKET}/{OBJECT}");
    let mut request = SignRequest { method: "PUT".to_string(), host: "127.0.0.1:9000".to_string(), path: target.clone(), query: Vec::new(), headers: Vec::new() };
    request.set_header("x-amz-content-sha256", "UNSIGNED-PAYLOAD");
    for (name, value) in signed {
        request.set_header(name, value);
    }
    sign_v4_with(&mut request, &SignParams::new(credentials.0, credentials.1, "", "us-east-1"), "s3", "UNSIGNED-PAYLOAD", Timestamp::now());
    let mut builder = ::http::Request::builder().method("PUT").uri(target).header("host", "127.0.0.1:9000");
    for (name, value) in request.headers.iter() {
        builder = builder.header(name, value);
    }
    for (name, value) in unsigned {
        builder = builder.header(*name, *value);
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    ReqHead::new(&parts.method, &parts.uri, &parts.headers, "127.0.0.1:5555", false)
}

fn root() -> (&'static str, &'static str) {
    ("rootaccesskey", "rootsecretkey1234")
}

async fn evaluate(server: &TestServer, cred: &Credentials, owner: bool, head: &ReqHead) -> (bool, bool, APIErrorCode) {
    let ctx = request_ctx(cred, owner, OBJECT);
    evaluate_replication_trust(&AuthCtx::of(server.app), &ctx, head, ObjRef { bucket: BUCKET, object: OBJECT }, policy::REPLICATE_OBJECT_ACTION).await
}

const MARKER: &str = xhttp::SRV_SOURCE_REPLICATION_REQUEST;
const STATUS: &str = xhttp::AMZ_BUCKET_REPLICATION_STATUS;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_with_no_replication_controls_is_not_asked_for_the_permission() {
    let server = TestServer::start("trust-plain").await;
    let anonymous = Credentials::default();
    let (trusted, replica, code) = evaluate(&server, &anonymous, false, &signed_head(root(), &[], &[])).await;
    assert_eq!((trusted, replica, code), (false, false, ERR_NONE), "an anonymous caller without controls is no replication peer and is not refused either");
    let (trusted, replica, code) = evaluate(&server, &root_credentials(), true, &signed_head(root(), &[], &[])).await;
    assert_eq!((trusted, replica, code), (false, false, ERR_NONE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_marker_of_the_owner_is_trusted_and_a_replica_status_with_it_makes_a_trusted_replica() {
    let server = TestServer::start("trust-owner").await;
    let marked = signed_head(root(), &[(MARKER, "true")], &[]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &marked).await, (true, false, ERR_NONE));

    let replica = signed_head(root(), &[(MARKER, "true"), (STATUS, "REPLICA")], &[]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &replica).await, (true, true, ERR_NONE));

    let status_only = signed_head(root(), &[(STATUS, "REPLICA")], &[]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &status_only).await, (false, false, ERR_NONE), "a replica without the exact marker is permitted, but not trusted");

    let wrong_value = signed_head(root(), &[(MARKER, "yes")], &[]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &wrong_value).await, (false, false, ERR_NONE), "header presence alone is no trust signal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn controls_the_signature_does_not_cover_earn_no_trust_and_a_replica_with_them_is_refused() {
    let server = TestServer::start("trust-unsigned").await;
    let marker_added = signed_head(root(), &[], &[(MARKER, "true")]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &marker_added).await, (false, false, ERR_NONE));
    let replica_added = signed_head(root(), &[(MARKER, "true")], &[(STATUS, "REPLICA")]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &replica_added).await, (false, false, ERR_ACCESS_DENIED));

    let mut unsigned = request_head_with(&[(MARKER, "true"), (STATUS, "REPLICA")]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &unsigned).await, (false, false, ERR_ACCESS_DENIED), "no signature at all");
    unsigned = request_head_with(&[]);
    assert_eq!(evaluate(&server, &root_credentials(), true, &unsigned).await, (false, false, ERR_NONE));
}

fn request_head_with(headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    map.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    for (name, value) in headers {
        map.insert(::http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &format!("/{BUCKET}/{OBJECT}").parse::<::http::Uri>().unwrap(), &map, "127.0.0.1:5555", false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_anonymous_caller_or_one_without_the_replication_permission_is_never_a_replication_peer() {
    let server = TestServer::start("trust-users").await;
    let marked = signed_head(root(), &[(MARKER, "true")], &[]);
    let replica = signed_head(root(), &[(MARKER, "true"), (STATUS, "REPLICA")], &[]);

    let anonymous = Credentials::default();
    assert_eq!(evaluate(&server, &anonymous, false, &marked).await, (false, false, ERR_NONE));
    assert_eq!(evaluate(&server, &anonymous, false, &replica).await, (false, false, ERR_ACCESS_DENIED), "an anonymous bucket policy grant must not turn the controls into trusted state");

    let user = user_without_rights(&server, "peerwithoutrights").await;
    assert_eq!(evaluate(&server, &user, false, &marked).await, (false, false, ERR_NONE), "the marker of a principal without the permission is dropped");
    assert_eq!(evaluate(&server, &user, false, &replica).await, (false, false, ERR_ACCESS_DENIED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_permission_of_a_request_without_the_request_info_is_denied_and_a_query_grant_cannot_confer_it() {
    let server = TestServer::start("trust-info").await;
    let auth = AuthCtx::of(server.app);
    let marked = signed_head(root(), &[(MARKER, "true")], &[]);
    let target = ObjRef { bucket: BUCKET, object: OBJECT };

    let bare = Ctx::background();
    assert!(!replication_permission_allowed(&auth, &bare, &marked, target, policy::REPLICATE_OBJECT_ACTION).await, "no caller is known");
    let ctx = request_ctx(&root_credentials(), true, OBJECT);
    assert!(replication_permission_allowed(&auth, &ctx, &marked, target, policy::REPLICATE_OBJECT_ACTION).await);

    let presigned = {
        let mut map = ::http::HeaderMap::new();
        map.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
        map.insert(::http::header::HeaderName::from_bytes(MARKER.as_bytes()).unwrap(), "true".parse().unwrap());
        ReqHead::new(&::http::Method::PUT, &format!("/{BUCKET}/{OBJECT}?X-Amz-Credential=rootaccesskey").parse::<::http::Uri>().unwrap(), &map, "127.0.0.1:5555", false)
    };
    assert!(!replication_permission_allowed(&auth, &ctx, &presigned, target, policy::REPLICATE_OBJECT_ACTION).await);
    let (_, replica_trusted, code) = evaluate_replication_trust(&auth, &ctx, &presigned, target, policy::REPLICATE_OBJECT_ACTION).await;
    assert!(!replica_trusted && code == ERR_NONE);
}
