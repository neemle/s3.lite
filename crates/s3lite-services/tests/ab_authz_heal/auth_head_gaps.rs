//! The caller of an STS request that comes with temporary credentials, the source trust of a request head, retention
//! requests without retention headers and the proxying of a request to another node.
use s3lite_iam::AuthPorts;
use s3lite_kernel::domain::kernel::pathjoin::get_key_separator;
use s3lite_ports::hubs::iam::TemporaryCredentials;
use s3lite_request_auth::auth_handler::{
    PutCaller, is_put_action_allowed_caller_with, proxy_head_by_node_index, proxy_head_by_token,
    signed_sts_caller,
};
use s3lite_service_core::cmd::{AuthCtx, ProxyCtx};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_services::cmd::iam_sys;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::endpoint::{ProxyEndpoint, new_endpoint};
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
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
use crate::remote_nodes::{node, Answer};
use crate::support::{request_head, signed_head};
use bytes::Bytes;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::internal::handlers::SourceTrust;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{TestServer, ROOT_SECRET_KEY};
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_temporary_credential_cannot_assume_a_role() {
    let server = TestServer::start("headgaps-temp").await;
    let auth = AuthCtx::of(server.app);
    let iam_sys = server.app.iam.iam_sys.read().clone().unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!(s3lite_time::Timestamp::now().timestamp() + 3600));
    claims.insert("parent".into(), serde_json::json!("sso-user"));
    let mut temporary = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    temporary.parent_user = "sso-user".to_string();
    iam_sys.set_temp_user(&Ctx::background(), &temporary.access_key, temporary.clone(), "").await.unwrap();

    let body = Bytes::from_static(b"Action=AssumeRole&Version=2011-06-15");
    let signed = signed_head("POST", "/", &body, (&temporary.access_key, &temporary.secret_key, &temporary.session_token), "sts");
    let (caller, code) = signed_sts_caller(&auth, &Ctx::background(), &signed, &body).await;
    assert_eq!(code, ERR_ACCESS_DENIED);
    assert!(caller.access_key.is_empty());
}

#[test]
fn a_head_can_carry_the_trust_policy_of_the_server_it_came_through() {
    let trust = Arc::new(SourceTrust::default());
    let head = request_head("GET", "/").with_source_trust(trust);
    assert_eq!(head.source_ip(), "10.0.0.1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retention_request_is_not_checked_when_it_carries_no_retention_at_all() {
    let server = TestServer::start("headgaps-retention").await;
    let auth = AuthCtx::of(server.app);
    let user = server.add_user("retainer", "retainersecret12345", None).await;
    let with = |name: &str| {
        let mut headers = ::http::HeaderMap::new();
        headers.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), "value".parse().unwrap());
        ReqHead::new(&::http::Method::PUT, &"/bucket/key".parse().unwrap(), &headers, "10.0.0.1:1", false)
    };
    // each header alone makes the permission necessary, and this user has none
    for name in ["x-amz-object-lock-retain-until-date", "x-minio-source-replication-retention-timestamp"] {
        let caller = PutCaller { bucket_name: "bucket", object_name: "key", request_tags: None, cred: &user, owner: false };
        let code = is_put_action_allowed_caller_with(&auth, &with(name), policy::PUT_OBJECT_RETENTION_ACTION, caller).await;
        assert_eq!(code, ERR_ACCESS_DENIED, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_is_proxied_to_the_node_a_token_or_an_index_names() {
    let (address, serving) = node(Answer::Live).await;
    let server = TestServer::start("headgaps-proxy").await;
    server.app.cells.rt.proxy_endpoints.write().push(ProxyEndpoint { endpoint: new_endpoint(&format!("http://{address}/drive")).unwrap(), transport: None });
    let ctx = Ctx::background();
    let pc = ProxyCtx { rt: server.app.host_ports(), ctx: &ctx };
    let head = request_head("GET", "/minio/admin/v3/heal");
    let body = Bytes::new();

    let by_index = proxy_head_by_node_index(&pc, &head, 0, false).await.expect("the node answers");
    assert_eq!(by_index.status, 200);
    assert!(proxy_head_by_node_index(&pc, &head, 5, false).await.is_none(), "no such node");
    assert!(proxy_head_by_node_index(&pc, &head, -1, false).await.is_none());

    let token = format!("plain-token{}0", get_key_separator());
    let (sub_token, reply) = proxy_head_by_token(&pc, &head, &body, &token, false).await;
    assert_eq!(sub_token, "plain-token");
    assert_eq!(reply.expect("proxied").status, 200);
    let (sub_token, reply) = proxy_head_by_token(&pc, &head, &body, "no-node-in-this-token", false).await;
    assert_eq!(sub_token, "no-node-in-this-token");
    assert!(reply.is_none());
    serving.abort();

    // the node is gone: a failed proxying is no reply, unless the error is asked for, and then it is not a success either
    server.app.cells.rt.proxy_endpoints.write().push(ProxyEndpoint { endpoint: new_endpoint("http://127.0.0.1:1/drive").unwrap(), transport: None });
    assert!(proxy_head_by_node_index(&pc, &head, 1, false).await.is_none());
    assert!(proxy_head_by_node_index(&pc, &head, 1, true).await.is_none());
    let (_, reply) = proxy_head_by_token(&pc, &head, &body, &format!("t{}1", get_key_separator()), true).await;
    assert!(reply.is_some(), "with the error asked for the token variant hands the error reply back");
}
