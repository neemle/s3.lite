//! The edges of the heal call: the target and the flags it names, a heal that runs when a second call comes, a token of
//! another node, the reply that waits for the start of a heal, and the heal state of a cluster.
use super::admin_support::{admin_call, proxy_to};
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::rest_kit::RestReq;
use anyhow::anyhow;
use crate::cmd::node;
use crate::cmd::admin_handlers::{
    HealResp, HealStream, extract_heal_init_params, get_aggregated_background_heal_state,
    heal_state_of_cluster,
};
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::admin_router::AdminAPIHandlers;
use crate::cmd::peer_rest_server::reply;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{
    AppState, AuthPorts, ErrorCodeMapExt, IamStoreSlots, NO_ERROR, NotificationPeerErr, ObjectIO,
    PoolDecommissionControl, SrDepsPorts, TierConfigEditing, TierLookup, document, handlers,
    new_notification_handle, pools,
};
use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use s3lite_types::domain::types::typed_errors::PeerError;
use s3lite_types::reloc::api_errors::{
    APIError, ERROR_CODES, ERR_HEAL_MISSING_BUCKET, ERR_INVALID_OBJECT_NAME, ERR_INVALID_REQUEST,
};
use s3lite_xl_storage::cmd::open;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::pkg::net as xnet;
use axum::body::Body;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;
use s3lite_testkit::http_server::{HttpServer, Resp};
use tokio::sync::mpsc;

const OPTIONS: &str = r#"{"recursive":true,"dryRun":false}"#;

fn heal_request(uri: &str) -> RestReq {
    RestReq::new(http::Request::builder().uri(uri).body(Body::empty()).unwrap())
}

fn variables(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn peer_error(error: Option<&str>) -> NotificationPeerErr {
    NotificationPeerErr { host: xnet::parse_host("10.0.0.2:9000").expect("a host"), err: error.map(|text| anyhow::anyhow!(text.to_string())) }
}

fn result_of(bytes: &[u8], api_err: APIError, err_body: &str) -> HealResp {
    HealResp { resp_bytes: bytes.to_vec(), api_err, err_body: err_body.to_string() }
}

fn stream(receiver: mpsc::Receiver<HealResp>, ctx: &Ctx) -> HealStream {
    HealStream { rx: receiver, ticker: tokio::time::interval(Duration::from_secs(3600)), ctx: ctx.clone(), path: "/api/v1/heal/docs".to_string(), deployment_id: "deployment".to_string(), first: false, done: false }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_target_of_a_heal_needs_its_bucket_and_a_valid_prefix() {
    let server = TestServer::start("heal-target").await;
    let sys_dirs = server.objects().sys_dirs().clone();
    let extract = |bucket_and_prefix: &[(&str, &str)], uri: &str| extract_heal_init_params(&variables(bucket_and_prefix), &heal_request(uri), OPTIONS.as_bytes(), &sys_dirs).map(|params| (params.bucket, params.obj_prefix));
    assert_eq!(extract(&[("prefix", "a/")], "/"), Err(ERR_HEAL_MISSING_BUCKET), "a prefix needs its bucket");
    assert_eq!(extract(&[("bucket", "docs"), ("prefix", "a//b")], "/"), Err(ERR_INVALID_OBJECT_NAME));
    assert_eq!(extract(&[("bucket", "docs"), ("prefix", "a/")], "/"), Ok(("docs".to_string(), "a/".to_string())));
    assert_eq!(extract(&[], "/"), Ok((String::new(), String::new())), "the whole cluster");
    assert_eq!(extract(&[("bucket", "docs")], "/?clientToken=t&forceStop"), Err(ERR_INVALID_REQUEST));
}

#[test]
fn the_result_of_a_heal_is_its_answer_or_the_error_document() {
    let ctx = Ctx::background();
    let fine = result_of(b"{\"ok\":true}", NO_ERROR.clone(), "");
    assert_eq!(fine.body(&ctx, "/heal", "dep").as_ref(), b"{\"ok\":true}");
    let failed = result_of(b"", ERROR_CODES.to_api_err(ERR_INVALID_REQUEST), "");
    let document = String::from_utf8(failed.body(&ctx, "/heal", "dep").to_vec()).unwrap();
    assert!(document.contains("InvalidRequest"), "{document}");
    assert_eq!(failed.error().description, ERROR_CODES.to_api_err(ERR_INVALID_REQUEST).description);
    let with_text = result_of(b"", ERROR_CODES.to_api_err(ERR_INVALID_REQUEST), "the heal says why");
    assert_eq!(with_text.error().description, "the heal says why");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stream_of_a_heal_ends_with_its_result_or_when_the_client_is_gone() {
    let ctx = Ctx::background().child();
    let (sender, receiver) = mpsc::channel(1);
    let mut open = stream(receiver, &ctx);
    open.first = true;
    let (first, open) = open.next().await.expect("the first filler");
    assert_eq!(first.unwrap().as_ref(), b" ");
    sender.send(result_of(b"done", NO_ERROR.clone(), "")).await.unwrap();
    let (last, open) = open.next().await.expect("the result");
    assert_eq!(last.unwrap().as_ref(), b"done");
    assert!(open.next().await.is_none(), "nothing after the result");
    let (sender, receiver) = mpsc::channel::<HealResp>(1);
    drop(sender);
    assert!(stream(receiver, &ctx).next().await.is_none(), "a heal that went away ends the stream");
    let (_sender, receiver) = mpsc::channel::<HealResp>(1);
    ctx.cancel();
    assert!(stream(receiver, &ctx).next().await.is_none(), "a client that went away ends the stream");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_waits_for_the_start_of_the_heal_and_then_streams_it() {
    let server = TestServer::start("heal-reply").await;
    let handlers = AdminAPIHandlers::of(server.app);
    let wait = Duration::from_millis(100);
    let (sender, receiver) = mpsc::channel(1);
    sender.send(result_of(b"{\"started\":true}", NO_ERROR.clone(), "")).await.unwrap();
    let (call, _) = admin_call(&server, "POST", "/api/v1/heal/docs", &[]);
    let started = handlers.heal_reply(&call, receiver, wait).await.ok().expect("the reply");
    assert_eq!(axum::body::to_bytes(started.into_body(), 1 << 20).await.unwrap().as_ref(), b"{\"started\":true}");
    let (sender, receiver) = mpsc::channel(1);
    sender.send(result_of(b"", ERROR_CODES.to_api_err(ERR_INVALID_REQUEST), "")).await.unwrap();
    let refused = handlers.heal_reply(&call, receiver, wait).await.err().expect("the error");
    assert_eq!(refused.0.status(), 400);
    let (sender, receiver) = mpsc::channel::<HealResp>(1);
    drop(sender);
    let nothing = handlers.heal_reply(&call, receiver, wait).await.ok().expect("a heal that left no result");
    assert_eq!(nothing.status(), 200);
    let (sender, receiver) = mpsc::channel(1);
    let late = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        sender.send(result_of(b"{\"late\":true}", NO_ERROR.clone(), "")).await.unwrap();
    });
    let slow = handlers.heal_reply(&call, receiver, wait).await.ok().expect("the stream");
    assert_eq!(slow.headers().get("content-type").and_then(|value| value.to_str().ok()), Some("text/event-stream"));
    let body = axum::body::to_bytes(slow.into_body(), 1 << 20).await.unwrap();
    late.await.unwrap();
    assert!(body.starts_with(b" ") && body.ends_with(b"{\"late\":true}"), "filler first, the result last: {:?}", String::from_utf8_lossy(&body));
    let (call, ctx) = admin_call(&server, "POST", "/api/v1/heal/docs", &[]);
    let (_sender, receiver) = mpsc::channel::<HealResp>(1);
    ctx.cancel();
    let gone = handlers.heal_reply(&call, receiver, Duration::from_secs(3600)).await.err().expect("a client that is gone");
    assert_eq!(gone.0.status(), 499);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_that_no_heal_knows_is_refused() {
    let server = TestServer::start("heal-token").await;
    server.make_bucket("docs").await;
    let finished = server.post("/api/v1/heal/docs?clientToken=unknown", "").await;
    assert_eq!(finished.json()["Summary"], "finished", "no heal runs on the path: it has finished");
    let started = server.post("/api/v1/heal/docs", OPTIONS).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let refused = server.post("/api/v1/heal/docs?clientToken=unknown", "").await;
    assert_eq!(refused.status, 400, "{}", refused.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_heal_of_the_same_path_gets_the_token_of_the_heal_that_runs() {
    let server = TestServer::start("heal-running").await;
    server.make_bucket("docs").await;
    for index in 0..150 {
        server.put_object("docs", &format!("objects/{index:03}"), b"payload").await;
    }
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let started = server.post("/api/v1/heal/docs", OPTIONS).await;
    assert_eq!(started.status, 200, "{}", started.text());
    let token = started.json()["clientToken"].as_str().expect("the token").to_string();
    assert!(token.contains(':'), "in a cluster the token names the node: {token}");
    let mut again = None;
    for _ in 0..200 {
        let reply = server.post("/api/v1/heal/docs", OPTIONS).await;
        if reply.status == 200 && reply.json()["clientToken"].as_str() == Some(token.as_str()) {
            again = Some(reply);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(again.is_some(), "a heal that runs hands out its token");
    let status = server.post(&format!("/api/v1/heal/docs?clientToken={token}"), "").await;
    assert_eq!(status.status, 200, "the token with the node is the token of the heal: {}", status.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_state_of_a_cluster_is_this_node_with_its_peers_when_some_report() {
    let server = TestServer::start("heal-cluster").await;
    let ctx = Ctx::background();
    let local = admin_types::BgHealState { scanned_items_count: 4, ..Default::default() };
    let peers = [admin_types::BgHealState { scanned_items_count: 6, ..Default::default() }];
    let (state, error) = heal_state_of_cluster(&ctx, local.clone(), (&peers, &[peer_error(None), peer_error(Some("down"))]));
    assert!(error.is_ok());
    assert_eq!(state.scanned_items_count, 10, "the peers that answered are merged");
    let (state, error) = heal_state_of_cluster(&ctx, local.clone(), (&peers, &[peer_error(Some("down"))]));
    assert_eq!((state.scanned_items_count, error.err().map(|error| error.to_string().contains("all remote servers failed"))), (0, Some(true)));
    assert!(heal_state_of_cluster(&ctx, local, (&[], &[])).1.is_err(), "a cluster that has no peer has none that reported");
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    assert_eq!(server.get("/api/v1/heal-status").await.status, 200, "this node reports for the cluster");
    let fresh: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (_, error) = get_aggregated_background_heal_state(fresh, &ctx, None).await;
    assert!(error.err().is_some_and(|error| s3lite_errkit::has(&error, &PeerError::ServerNotInitialized)), "a node whose background heal is not up");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_that_has_ended_is_started_again_by_a_call_without_token() {
    let server = TestServer::start("heal-ended").await;
    server.make_bucket("docs").await;
    let started = server.post("/api/v1/heal/docs", OPTIONS).await;
    let token = started.json()["clientToken"].as_str().expect("the token").to_string();
    let mut finished = false;
    for _ in 0..80 {
        if server.post(&format!("/api/v1/heal/docs?clientToken={token}"), "").await.json()["Summary"] == "finished" {
            finished = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(finished, "the heal of an empty bucket finishes");
    let again = server.post("/api/v1/heal/docs", OPTIONS).await;
    assert_eq!(again.status, 200, "{}", again.text());
    assert_ne!(again.json()["clientToken"].as_str(), Some(token.as_str()), "a new heal with a token of its own");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_of_another_node_is_answered_by_that_node() {
    let server = TestServer::start("heal-proxy").await;
    server.make_bucket("docs").await;
    let node = HttpServer::start(|_, _| Resp::text(202, "the heal of the other node"));
    proxy_to(server.app, &node);
    let reply = server.post("/api/v1/heal/docs?clientToken=token%3A0", "").await;
    assert_eq!((reply.status, reply.text().as_str()), (202, "the heal of the other node"));
    assert_eq!(node.requests().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heal_call_needs_the_heal_action_and_a_body_of_its_size() {
    let server = TestServer::start("heal-refused-calls").await;
    assert_eq!(server.put("/api/v1/users/nobody", r#"{"secretKey":"nobody-secret-12","status":"enabled"}"#).await.status, 200);
    let denied = server.send(server.call("POST", "/api/v1/heal/docs").body(OPTIONS).as_user("nobody", "nobody-secret-12")).await;
    assert_eq!(denied.status, 403);
    let large = server.post("/api/v1/heal/docs", vec![b' '; (2 << 20) as usize]).await;
    assert_eq!(large.status, 400, "{}", large.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_whose_peers_all_fail_has_no_heal_state() {
    let server = TestServer::start("heal-peers-down").await;
    let mut pools = EndpointServerPools::default();
    pools.add_entry(PoolEndpoints { endpoints: Endpoints(vec![new_endpoint("http://peer-one.invalid:9000/data").expect("an endpoint")]), ..Default::default() }).expect("a pool");
    *server.app.cells.rt.endpoints.write() = pools.clone();
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *server.app.notify.notification_sys.write() = Some(new_notification_handle(pools, server.app));
    let reply = server.get("/api/v1/heal-status").await;
    assert_eq!(reply.status, 500, "{}", reply.text());
    assert!(reply.text().contains("all remote servers failed"), "{}", reply.text());
}
